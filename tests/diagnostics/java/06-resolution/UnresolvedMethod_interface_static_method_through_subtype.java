//! verdict: javac 27.0.1.1 reject h=7c765fb7ead25d26 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@12:16 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@19:15 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@21:15 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@23:16
interface Shape {
    static Shape unit() {
        return null;
    }
}

interface Polygon extends Shape {}

class Square implements Polygon {
    Shape bare() {
        return unit();
//             ^ J06005 interface-static-method-through-subtype
    }
}

class Use {
    void f(Square square) {
        Square.unit();
//~^ J06005 interface-static-method-through-subtype
        square.unit();
//~^ J06005 interface-static-method-through-subtype
        Polygon.unit();
//~^ J06005 interface-static-method-through-subtype
        Shape.unit();
    }
}
