//! tests: J09010 permits-clause
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=c66b57672c22795b compiler.warn.raw.class.use@11:50
// A `permits` clause names classes, not types, so a generic subclass named
// there is no raw use, while the same class's raw `implements Comparable` is
// one (JLS 8.1.6, REQ-5816). junit's `DynamicNode.Configuration` is the
// shape.
sealed interface Shape<T extends Shape<T>> permits Shape.Open, Shape.Closed {
    abstract non-sealed class Open<T extends Shape<T>> implements Shape<T> {}

    final class Closed implements Shape<Closed>, Comparable {
//~^ J09010 permits-clause
        public int compareTo(Object other) {
            return 0;
        }
    }
}
