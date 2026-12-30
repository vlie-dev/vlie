//! tests: J08018 matching-nested-pattern-count
//! tests: J08017 explicit-record-pattern-type
//! tests: J08016 well-formed-record-patterns
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f7cd928146aa4c26
class Shapes {
    record Point(int x, int y) {}
    record Line(Point from, Point to) {}
    record Box<T>(T content) {}

    int test(Object o) {
        if (o instanceof Line(Point(var x, var y), Point to)) {
            return x + y + to.x();
        }
        if (o instanceof Box<?>(String s)) {
            return s.length();
        }
        return switch (o) {
            case Point(int x, int y) -> x + y;
            default -> 0;
        };
    }
}
