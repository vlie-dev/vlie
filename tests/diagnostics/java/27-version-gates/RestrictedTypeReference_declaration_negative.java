//! tests: J27023 yield-type-declared
//! release: 13
//! verdict: javac 27.0.1.1 accept h=131ed1ab0707fadd compiler.warn.restricted.type.not.allowed@5:11
class Names {
    class yield {}
//~^ J27015 type-declared-with-restricted-name
}
