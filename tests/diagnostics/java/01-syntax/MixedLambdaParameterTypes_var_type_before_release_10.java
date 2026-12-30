//! tests: J01066 var-type-before-release-10
//! release: 9
//! verdict: javac 27.0.1.1 accept h=fe59a961a24fa7bc compiler.warn.restricted.type.not.allowed@4:7 compiler.warn.restricted.type.not.allowed@5:22 compiler.warn.restricted.type.not.allowed@6:19
class var {} //~ J27015 type-declared-with-restricted-name
interface F { void m(var a, int b); } //~ J27015 restricted-name-as-a-type
class V9 { F f = (var a, int b) -> {}; } //~ J27015 restricted-name-as-a-type
