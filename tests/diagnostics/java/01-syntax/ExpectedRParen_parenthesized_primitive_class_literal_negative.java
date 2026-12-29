//! tests: J01002 parenthesized-primitive-class-literal
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4355b2bc07b6f33b
// A `(` before a primitive type opens a cast only when `)` closes the type:
// a primitive or primitive array class literal in parentheses is an operand.
class Literals {
    boolean bytes(Class<?> c) {
        return (byte[].class == c);
    }

    boolean matrix(Class<?> c) {
        return (int[][].class == c) || (int.class == c);
    }

    Object casts(Object o, long l) {
        int[] a = (int[]) o;
        int i = (int) -l;
        return (byte[][]) o;
    }
}
