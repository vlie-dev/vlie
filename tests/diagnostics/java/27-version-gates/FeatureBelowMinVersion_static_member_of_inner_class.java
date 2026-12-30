//! release: 15
//! tests: J27014 static-member-of-inner-class-below-release-16
//! verdict: javac 27.0.1.1 reject h=c6b010f6d8ae1b88 compiler.err.icls.cant.have.static.decl@6:20 compiler.err.icls.cant.have.static.decl@9:21 compiler.err.static.declaration.not.allowed.in.inner.classes@12:9 compiler.err.icls.cant.have.static.decl@20:24
class Outer {
    class Inner {
        static int count;
//                 ^^^^^ J27014 static-member-of-inner-class-below-release-16

        static void reset() {}
//                  ^^^^^ J27014 static-member-of-inner-class-below-release-16

        enum Mode { ON, OFF }
//      ^^^^ J27014 static-member-of-inner-class-below-release-16

        static final int LIMIT = 10;
    }

    void run() {
        class Local {
            static int hits;
//                     ^^^^ J27014 static-member-of-inner-class-below-release-16
        }
    }
}
