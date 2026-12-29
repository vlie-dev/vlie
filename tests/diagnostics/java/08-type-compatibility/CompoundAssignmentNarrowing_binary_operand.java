//! xlint: lossy-conversions
//! verdict: javac 25.0.5 accept h=35594224e31d3d28 compiler.warn.possible.loss.of.precision@5:29
class CompoundAssignmentNarrowingBinary {
    void f(byte b) {
        b += System.nanoTime();
//           ^ J08012 binary-operand
    }
}
