//! tests: J09019 array-creation-with-type-arguments
//! verdict: javac 27.0.1.1 reject h=0c5e3b02113e978a compiler.err.cannot.create.array.with.type.arguments@4:27
class Factory {
    Object[] slots = new <Integer> Object[3];
//~^ J09019 array-creation-with-type-arguments
}
