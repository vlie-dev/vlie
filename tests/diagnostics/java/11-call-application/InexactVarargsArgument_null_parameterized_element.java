//! tests: J11008 null-for-parameterized-element
//! verdict: javac 27.0.1.1 accept h=7ea4135d441a83a4 compiler.warn.inexact.non-varargs.call@8:45
// `null` passed by fixed arity where the varargs element type is
// parameterized, `Class<?>`, is one element or the whole array alike; a
// cast says which.
class Reflect {
    void m() throws Exception {
        Object.class.getDeclaredMethod("m", null);
        //~^ J11008 null-for-parameterized-element
        Object.class.getDeclaredMethod("m", (Class<?>[]) null);
        Object.class.getDeclaredMethod("m");
    }
}
