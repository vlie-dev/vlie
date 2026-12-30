//! tests: J14006 syntax-error-in-initializer
//! verdict: javac 27.0.1.1 reject h=2af352dbfb8be3c4 compiler.err.illegal.start.of.expr@6:20
// javac checks a record's field once it has read the declaration, so the
// syntax error in its initializer hides the check.
record Box(int w) {
    int area = 1 + ;
//~^ J01008
}
