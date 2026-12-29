//! tests: J01027 annotations-after-declaration
//! verdict: javac 25.0.5 reject h=a11ddcb411c032af compiler.err.premature.eof@8:69
import java.util.List; //~ J50001 single-type-import-unused

class Raw {}

// The annotation modifies nothing, so it suppresses nothing.
@SuppressWarnings("unused") //~ J01027 annotations-after-declaration