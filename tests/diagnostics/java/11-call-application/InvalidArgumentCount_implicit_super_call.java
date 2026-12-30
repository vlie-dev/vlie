//! verdict: javac 27.0.1.1 reject h=fe3fcb8d0bee7674 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@10:1 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@15:20
// A constructor that invokes no other one starts with an implicit `super()`
// (JLS 8.8.7), and a class that declares none has a default constructor
// that calls it (JLS 8.8.9); javac resolves the superclass constructor for
// no arguments, at the body's `{` and at the class.
class Needs {
    Needs(int count) {}
}

class SubNeeds extends Needs {
//~^ J11001 default-constructor-super-call
}

class SubNeedsCtor extends Needs {
    SubNeedsCtor() {
//                 ^ J11001 implicit-super-call
    }
}
