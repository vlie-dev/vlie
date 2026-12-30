//! verdict: javac 27.0.1.1 reject h=d43387f4e1a8bdec compiler.err.cant.resolve.args(-,kindname.constructor)@12:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:19
class Shape {
    Shape(int side) {
    }

    Shape(int width, int height) {
    }
}

class Canvas {
    void draw() {
        new Shape("wide") {};
//      ^ J11015 only-overload-of-the-arity
//                ^ J11003
    }
}
