//! xlint: overrides
//! verdict: javac 25.0.5 accept h=5cba612dfa24e45b compiler.warn.override.varargs.extra(compiler.misc.varargs.override,-)@5:16
class Log extends java.io.PrintWriter {
    Log() { super(System.out); }
    public Log printf(String format, Object[] args) { return this; } //~ J13017 class-file-varargs
}
