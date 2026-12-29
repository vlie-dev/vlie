//! tests: J27015 type-declared-with-restricted-name
//! release: 9
//! verdict: javac 27.0.1.1 accept h=13f4f36932c38858 compiler.warn.restricted.type.not.allowed@5:11 compiler.warn.restricted.type.not.allowed@7:11
class Names {
    class var {}
    //~^ J27015 type-declared-with-restricted-name
    class yield {}
    //~^ J27015 type-declared-with-restricted-name
}
