//! verdict: javac 27.0.1.1 reject h=5a3166ddc1673a0e compiler.err.unexpected.type@3:24 compiler.err.dot.class.expected@3:27 compiler.err.unexpected.type@6:34 compiler.err.dot.class.expected@6:39
class Values {
    Object one = String[] + 3;
//               ^ J01089 reference-array-type-as-a-value
//               ^ J08006 reference-array-type-as-a-value
    Object two = java.lang.String[][] + 3;
//               ^ J01089 reference-array-type-as-a-value
//               ^ J08006 reference-array-type-as-a-value
}
