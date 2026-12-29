//! release: 13
//! verdict: javac 27.0.1.1 reject h=b078dddf62e4cef6 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@4:5 compiler.warn.illegal.ref.to.restricted.type@4:5 compiler.warn.restricted.type.not.allowed@4:5
class Names {
    yield make() { return null; }
//~^ J27015 restricted-name-as-a-type
//~^^ J27023 yield-type-use-below-release-14
//~^^^ J06007 restricted-type-name-without-a-declaration
}
