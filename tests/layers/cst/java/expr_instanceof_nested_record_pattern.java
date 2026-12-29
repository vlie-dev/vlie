class C {
    record Point(int x, int y) {}
    record Pair(Point first, Point second) {}

    Object x;

    void m() {
        var v = x instanceof Pair(Point(int x1, int y1), Point(int x2, int y2));
    }
}
