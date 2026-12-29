//! tests: J01097 same-simple-name-from-class-file
//! verdict: javac 25.0.5 reject h=816de760288a9955 compiler.err.incorrect.receiver.type@4:23
class String {
    void run(java.lang.String this) {} //~ J01097 same-simple-name-from-class-file
}
