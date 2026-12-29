//! verdict: javac 27.0.1.1 reject h=72bd55069482db94 compiler.err.unreported.exception.need.to.catch.or.throw@10:21
// A constructor that invokes no other one starts with an implicit `super()`
// (JLS 8.8.7), which throws what the superclass constructor declares, at the
// body's `{` (JLS 11.2.1).
class Throws {
    Throws() throws Exception {}
}

class SubThrowsCtor extends Throws {
    SubThrowsCtor() {
//                  ^ J23001 implicit-super-call
    }
}

class SubThrowsDeclared extends Throws {
    SubThrowsDeclared() throws Exception {
    }
}
