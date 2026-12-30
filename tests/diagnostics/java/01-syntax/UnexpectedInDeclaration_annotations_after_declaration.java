//! tests: J01053 annotations-after-declaration
//! verdict: javac 27.0.1.1 reject h=e216dba3acd2f88a compiler.err.premature.eof@8:69
import java.util.List; //~ J50001 single-type-import-unused

class Raw {}

// The annotation modifies nothing, so it suppresses nothing.
@SuppressWarnings("unused") //~ J01053 annotations-after-declaration