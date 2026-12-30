//! tests: J50002 suppressed-by-foreign-names
//! enable: J50002
//! varies: no class of the annotation's name is on the classpath, so the name counts by its text
//! verdict: javac 27.0.1.1 reject h=cb83d425ac184be5 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@6:6 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@12:6
class UnusedLocalVariable_suppressed_by_unresolved_annotation {
    @SuppressLint("J50002")
//   ^^^^^^^^^^^^ J06007
    void suppressed() {
        int a = 1;
    }

    @Other("J50002")
//   ^^^^^ J06007
    void reported() {
        int b = 2; //~ J50002
    }
}
