//! tests: J08031 type-variable-with-arguments
//! varies: a malformed parameterized bound names its own type variable
//! verdict: javac 27.0.1.1 reject h=6f9f7199c150a79c compiler.err.type.found.req(compiler.misc.type.parameter,-)@4:36
class ParameterizedBound<T extends T<String>> {}
//~^ J08031 type-variable-with-arguments
