//! tests: J27010 compact-source-file-member-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=196e45a8b7e562bb
// ===== file: Script.java =====
record Point(int x, int y) {}

sealed interface Shape {}

final class Circle implements Shape {}

@Deprecated
int count = 0;

@Deprecated
void main() {
    List<Point> points = List.of(new Point(1, 2));
    Shape s = new Circle();
    int n = switch (s) {
        case Circle c -> 1;
    };
    count = Helper.sum(points.size(), n);
    IO.println(count);
}

static class Helper {
    static int sum(int a, int b) {
        return a + b;
    }
}
