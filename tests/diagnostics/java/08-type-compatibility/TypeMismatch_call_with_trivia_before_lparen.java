//! tests: J08001 call-with-trivia-before-lparen
//! verdict: javac 27.0.1.1 reject h=fe8b6f5caed1f5eb compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:31
class A {
    String m(int x) { return ""; }
    int f() {
        return m /* trivia */ (1);
//             ^^^^^^^^^^^^^^^^^^ J08001 call-with-trivia-before-lparen
    }
}
