//! tests: J10002 constructor-reference-to-outer-member-class-from-inner-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=df2715367cd20c58
import java.util.function.BiFunction;

class Outer {
    static <R> R apply(BiFunction<String, Integer, R> f) { return f.apply("a", 1); }

    static class Point {
        Point(String name, Integer x) {}
    }

    class Inner {
        void m() {
            Point p = apply(Point::new);
            BiFunction<String, Integer, Point> f = Point::new;
        }
    }
}
