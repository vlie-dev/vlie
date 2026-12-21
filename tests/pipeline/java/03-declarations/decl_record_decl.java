record Point(int x, int y) implements Comparable<Point> {
    public int compareTo(Point other) {
        return Integer.compare(x + y, other.x() + other.y());
    }
}
