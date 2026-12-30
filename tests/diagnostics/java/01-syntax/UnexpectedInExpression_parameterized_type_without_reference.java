//! tests: J06007 erroneous-type-operand
//! verdict: javac 27.0.1.1 reject h=57d9c6948e0fe37f compiler.err.illegal.start.of.expr@5:40 compiler.err.expected@9:25
class ParameterizedTypeWithoutMethodReference {
    Object missingReference() {
        return java.util.List<String>[]; //~ J01029 parameterized-type-without-reference
    }

    Object indexedType(int a, int b) {
        return a < b > [0]; //~ J01003 nonempty-parameterized-type-dimension
    }
}
