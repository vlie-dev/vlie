//! verdict: javac 27.0.1.1 reject h=a1f716ec17522b03 compiler.err.switch.expression.no.result.expressions@8:16
class S {
    sealed interface Shape permits Circle, Square {}
    record Circle() implements Shape {}
    record Square() implements Shape {}

    int noResult(Shape s) {
        return switch (s) { case Circle c -> throw new IllegalStateException(); case Square q -> throw new IllegalStateException(); };
//             ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J20007 sealed-arms-all-throw
    }
}
