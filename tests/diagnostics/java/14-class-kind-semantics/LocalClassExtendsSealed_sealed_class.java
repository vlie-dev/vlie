//! verdict: javac 27.0.1.1 reject h=551db7ba9c5b6935 compiler.err.local.classes.cant.extend.sealed(compiler.misc.local,-)@4:15
sealed class Shape permits Circle {
    void build() {
        final class Square extends Shape { }
//~^ J14024 local-class-extends-a-sealed-class
    }
}

final class Circle extends Shape { }
