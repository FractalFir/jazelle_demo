const ICONST_0: u8 = 0x03;
const ILOAD_1: u8 = 0x1b;
const ALOAD_0: u8 = 0x2a;
const IRETURN: u8 = 0xac;

const GETFIELD_QUICK: u8 = 0xd0;
const PUTFIELD_QUICK: u8 = 0xd4;
const GETFIELD_W_QUICK: u8 = 0xd8;
const PUTFIELD_W_QUICK: u8 = 0xdc;
const LDC_QUICK: u8 = 0xe0;
const LDC_W_QUICK: u8 = 0xe4;
const LDC2_W_QUICK: u8 = 0xe8;
const GETSTATIC_QUICK: u8 = 0xec;
const PUTSTATIC_QUICK: u8 = 0xf0;

/// 256 opcodes, plus exception/error handlers.
const HANDLER_COUNT: usize = 262;
/// The hardware requires the table to be aligned to 1024 bytes.
#[repr(C, align(1024))]
struct HandlerTable([usize; HANDLER_COUNT]);

/// The Java stack consists of 32-bit words.
struct JavaStack([u32; 1024]);

/// A tiny, Jazelle-accelerated JVM.
struct Jvm {
    handlers: Box<HandlerTable>,
    stack: Box<JavaStack>,
    locals: Box<[u32; 64]>,
    constant_pool: Box<[u32; 256]>,
}

/// The values needed by Jazelle.
#[repr(C)]
struct EntryState {
    handlers: *const HandlerTable, // r5
    stack: *mut u32,               // r6
    locals: *mut u32,              // r7
    constant_pool: *const u32,     // r8
    bytecode: *const u8,           // lr
}

#[unsafe(naked)]
unsafe extern "C" fn enter_jazelle(state: *const EntryState) -> *mut u32 {
    core::arch::naked_asm!(
        "push {{r4-r11, lr}}",
        "ldr r5, [r0, #0]",  // array of software fallbacks
        "ldr r6, [r0, #4]",  // Java stack pointer
        "ldr r7, [r0, #8]",  // Java local variables
        "ldr r8, [r0, #12]", // constant pool
        "ldr lr, [r0, #16]", // pointer to the Java bytecode we will run
        "adr r9, 1f",        // return address for exit_jazelle
        "adr r12, 1f",       // the CPU will jump here if it can't enter Jazelle
        "bxj r12",           // and we are in Java land!
        "1:",
        "pop {{r4-r11, pc}}",
    )
}

/// Jazelle jumps here on `ireturn`. Save the Java stack pointer,
/// and return to `enter_jazelle`.
#[unsafe(naked)]
unsafe extern "C" fn exit_jazelle() {
    core::arch::naked_asm!("mov r0, r6", "bx r9")
}

impl Jvm {
    fn new() -> Self {
        Self {
            handlers: Box::new(HandlerTable([0; HANDLER_COUNT])),
            stack: Box::new(JavaStack([0; 1024])),
            locals: Box::new([0; 64]),
            constant_pool: Box::new([0; 256]),
        }
    }
    fn set_c2(&self, value: u32) {
        unsafe { core::arch::asm!("mcr p14, 7, {v}, c2, c0, 0", v = in(reg) value) };
    }
    /// Enables the specified opcode.
    fn enable_bytecode(&self, opcode: u8) {
        assert!((GETFIELD_QUICK..=PUTSTATIC_QUICK).contains(&opcode) && opcode.is_multiple_of(4));
        let i = u32::from(opcode - GETFIELD_QUICK) / 4;
        let value = 0x4000 + 0x1001 * i;
        unsafe { core::arch::asm!("mcr p14, 7, {v}, c4, c0, 0", v = in(reg) value) };
    }
    /// Writes to c0, to disable all the enabled bytecodes.
    fn disable_bytecodes(&self) {
        unsafe { core::arch::asm!("mcr p14, 7, {v}, c0, c0, 0", v = in(reg) 0u32) };
    }
    /// Runs the bytecode, and returns the top of the Java stack.
    fn run(&mut self, bytecode: &[u8]) -> u32 {
        // We always need a handler for `ireturn`, in order to be able to get back to Rust.
        self.handlers.0[IRETURN as usize] = exit_jazelle as unsafe extern "C" fn() as usize;
        self.set_c2(1); // turn Jazelle on
        let code = cp_to_exec(bytecode);
        let state = EntryState {
            handlers: &raw const *self.handlers,
            stack: self.stack.0.as_mut_ptr(),
            locals: self.locals.as_mut_ptr(),
            constant_pool: self.constant_pool.as_ptr(),
            bytecode: code,
        };
        let stack_pointer = unsafe { enter_jazelle(&raw const state) };
        unsafe { *stack_pointer.sub(1) }
    }
}

// Java instructions are just another mode of the ARM processor, like Thumb, meaning they have to be in executable memory.
fn cp_to_exec(bytecode: &[u8]) -> *const u8 {
    unsafe {
        let page = libc::mmap(
            core::ptr::null_mut(),
            4096,
            libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        );
        assert_ne!(page, libc::MAP_FAILED);
        let page = page.cast::<u8>();
        core::ptr::copy_nonoverlapping(bytecode.as_ptr(), page, bytecode.len());
        flush_icache(page, bytecode.len());
        page
    }
}

/// ARM's `cacheflush` syscall, needed to flush the instruction cache, to make sure new instructions are seen.
/// This is not, technically speaking, strictly needed in this case, because the pages we allocate are new pages,
/// meaning they don't contain previous code. But things like just-in-time compilers need to take care of the
/// instruction cache like this. If you were to rewrite the Java bytecode, like a Jazelle virtual machine using
/// quickening would, this would prevent the CPU from seeing stale instructions.
fn flush_icache(start: *const u8, len: usize) {
    unsafe { libc::syscall(0xf0002, start as usize, start as usize + len, 0) };
}

#[repr(C)]
struct Object {
    header: [u32; 4],
    fields: [u32; 4],
}

fn main() {
    let mut jvm = Jvm::new();

    // Linux doesn't have proper Jazelle support, meaning it doesn't save registers on context switch,
    // so we have to do it here ourselves to make sure previous values don't persist across runs.
    jvm.disable_bytecodes();
    for opcode in [GETFIELD_QUICK, PUTFIELD_QUICK, GETFIELD_W_QUICK, PUTFIELD_W_QUICK, LDC_QUICK, LDC_W_QUICK, LDC2_W_QUICK, GETSTATIC_QUICK, PUTSTATIC_QUICK] {
        jvm.enable_bytecode(opcode);
    }

    // This object layout mimics the initial value of the object layout configuration register at the Pi's boot.
    // We have a 4-word header, followed by fields.
    let mut object = Object {
        header: [0; 4],
        fields: [0x1111_1111, 0x2222_2222, 0x3333_3333, 0x4444_4444],
    };
    let handle = Box::new(&raw mut object);
    jvm.locals[0] = (&raw const *handle) as u32;

    assert_eq!(jvm.run(&[ALOAD_0, GETFIELD_QUICK, 0x01, 0x00, IRETURN]), 0x2222_2222);

    jvm.locals[1] = 0x5555_5555;
    jvm.run(&[ALOAD_0, ILOAD_1, PUTFIELD_QUICK, 0x02, 0x00, ICONST_0, IRETURN]);
    assert_eq!(unsafe { core::ptr::read_volatile(&raw const object.fields[2]) }, 0x5555_5555);

    assert_eq!(jvm.run(&[ALOAD_0, GETFIELD_W_QUICK, 0x00, 0x00, IRETURN]), 0x2222_2222);
    assert_eq!(jvm.stack.0[0], 0x1111_1111);

    jvm.run(&[ALOAD_0, ILOAD_1, ILOAD_1, PUTFIELD_W_QUICK, 0x00, 0x00, ICONST_0, IRETURN]);
    assert_eq!(unsafe { core::ptr::read_volatile(&raw const object.fields) }[0..2], [0x5555_5555, 0x5555_5555]);

    jvm.constant_pool[2] = 100;
    assert_eq!(jvm.run(&[LDC_QUICK, 0x02, IRETURN]), 100);

    jvm.constant_pool[5] = 500;
    assert_eq!(jvm.run(&[LDC_W_QUICK, 0x00, 0x05, IRETURN]), 500);

    jvm.constant_pool[6] = 0x1234;
    jvm.constant_pool[7] = 0x5678;
    assert_eq!(jvm.run(&[LDC2_W_QUICK, 0x00, 0x06, IRETURN]), 0x5678);
    assert_eq!(jvm.stack.0[0], 0x1234);

    // A static - a constant pool entry pointing to a block, holding the pointer to the static.
    let mut value: u32 = 7;
    let mut statics = [0u32; 16];
    statics[10] = (&raw mut value) as u32;
    jvm.constant_pool[3] = statics.as_ptr() as u32;

    assert_eq!(jvm.run(&[GETSTATIC_QUICK, 0x00, 0x03, IRETURN]), 7);

    jvm.locals[1] = 8;
    jvm.run(&[ILOAD_1, PUTSTATIC_QUICK, 0x00, 0x03, ICONST_0, IRETURN]);
    assert_eq!(unsafe { core::ptr::read_volatile(&raw const value) }, 8);

    jvm.disable_bytecodes();
    println!("All 9 quick opcodes work!");
}
