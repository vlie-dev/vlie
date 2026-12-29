//! verdict: javac 27.0.1.1 reject h=d87a56c7861ae485 compiler.err.cant.resolve.args(-,kindname.constructor)@11:15 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@11:25
class Outer {
    class Inner {
        Inner(int id) {
        }
    }
}

class Builder {
    void build(Outer outer) {
        outer.new Inner("one") {};
//            ^ J11015 qualified-creation
//                      ^ J11003
    }
}
