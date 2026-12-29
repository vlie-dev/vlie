//! verdict: javac 27.0.1.1 reject h=199c40f029f03ec2 compiler.err.not.within.bounds@7:11 compiler.err.not.within.bounds@9:18
class Outer<E extends Enum<E>> {
    class Inner<T extends Number> {}

    static class Nested<T extends CharSequence> {}

    Inner<String> inner;
       // ^^^^^^ J09003 nested-class-bound
    Outer.Nested<Integer> nested;
              // ^^^^^^^ J09003 nested-class-bound
}
