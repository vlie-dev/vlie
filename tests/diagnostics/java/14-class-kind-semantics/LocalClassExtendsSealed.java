//! verdict: javac 27.0.1.1 reject h=3bd6baf34c09b81d compiler.err.local.classes.cant.extend.sealed(compiler.misc.local,-)@8:9 compiler.err.local.classes.cant.extend.sealed(compiler.misc.anonymous,-)@10:31
sealed interface Shape permits Square {}

final class Square implements Shape {}

class Use {
    void f() {
        class Local implements Shape {}
//      ^^^^^^^^^^^ J14024 local-class-of-a-sealed-interface
        Shape s = new Shape() {};
//                            ^^ J14024 anonymous-class-of-a-sealed-interface
    }
}
