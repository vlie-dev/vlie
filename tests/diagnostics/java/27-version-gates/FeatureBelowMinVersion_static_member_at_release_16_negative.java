//! release: 16
//! tests: J27014 static-member-of-inner-class-at-release-16
//! expect: none
//! verdict: javac 25.0.5 accept h=4485afa7258be028
class Outer {
    class Inner {
        static int count;

        static void reset() {}

        enum Mode { ON, OFF }

        static class Deeper {}
    }
}
