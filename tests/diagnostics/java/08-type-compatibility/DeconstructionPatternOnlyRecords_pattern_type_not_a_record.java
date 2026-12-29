//! tests: J08016 pattern-type-not-a-record
//! tests: J08017 pattern-type-written-var
//! tests: J08018 too-few-nested-patterns
//! tests: J08018 too-many-nested-patterns
//! verdict: javac 27.0.1.1 reject h=65393a4035c6446b compiler.err.deconstruction.pattern.only.records@11:26 compiler.err.deconstruction.pattern.var.not.allowed@15:31 compiler.err.incorrect.number.of.nested.patterns@19:26 compiler.err.incorrect.number.of.nested.patterns@23:29
class Shapes {
    record Point(int x, int y) {}
    record Line(Point from, Point to) {}

    boolean test(Object o) {
        if (o instanceof String(var content)) {
//~^ J08016 pattern-type-not-a-record
            return true;
        }
        if (o instanceof Line(var(var x, var y), var to)) {
//~^ J08017 pattern-type-written-var
            return true;
        }
        if (o instanceof Point(var x)) {
//~^ J08018 too-few-nested-patterns
            return true;
        }
        return o instanceof Point(var x, var y, var z);
//~^ J08018 too-many-nested-patterns
    }
}
