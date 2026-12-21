//! verdict: javac 25.0.5 reject h=ed80467443ad5044 compiler.err.record.patterns.annotations.not.allowed@5:29
class Shapes {
    record Point(int x, int y) {}
    boolean test(Object o) {
        return o instanceof @Deprecated Point(int x, int y);
        //~^ J15038 annotated-record-pattern
    }
}
