//! tests: J09010 raw-array-spelling-javac-accepts
//! expect: none
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=eb1cac740f6c9228
import java.io.Serializable;
import java.util.List;
import java.util.function.IntFunction;

// Condition: an array of a raw type in a cast, an `instanceof` with no
// pattern, a class literal and an array constructor reference, and a raw
// part of an intersection cast, are the spellings javac accepts.
class Checks {
    void run(Object o) {
        Object cast = (List[]) o;
        boolean is = o instanceof List[];
        Object type = List[].class;
        IntFunction<Object> make = List[]::new;
        Object both = (Comparable & Serializable) o;
    }
}
