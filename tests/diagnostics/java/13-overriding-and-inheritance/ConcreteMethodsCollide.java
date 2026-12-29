//! verdict: javac 27.0.1.1 reject h=23da207300a5a3be compiler.err.concrete.inheritance.conflict@7:1
class Base<T> {
    void put(T value) { }
    void put(String value) { }
}

class Strings extends Base<String> { }
//~^ J13021 superclass-parameterized-into-equal-signatures
