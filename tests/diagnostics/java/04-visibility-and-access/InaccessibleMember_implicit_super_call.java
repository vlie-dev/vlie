//! verdict: javac 27.0.1.1 reject h=a36f714c9a77ba4c compiler.err.report.access@10:1 compiler.err.report.access@15:21
// A constructor that invokes no other one starts with an implicit `super()`
// (JLS 8.8.7), and a class that declares none has a default constructor
// that calls it (JLS 8.8.9); javac checks the access of the superclass
// constructor each selects, at the body's `{` and at the class.
class Hidden {
    private Hidden() {}
}

class SubHidden extends Hidden {
//~^ J04001 default-constructor-super-call
}

class SubHiddenCtor extends Hidden {
    SubHiddenCtor() {
//                  ^ J04001 implicit-super-call
        int a = 1;
    }
}
