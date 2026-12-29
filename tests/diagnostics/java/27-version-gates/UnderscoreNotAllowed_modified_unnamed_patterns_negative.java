//! tests: J27012 modified-unnamed-patterns
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f9223d104a9ffd58
@interface Marker {}

record Pair(Object first, Object second) {}

class Patterns {
    boolean tested(Object o) {
        return o instanceof Pair(@Marker _, final _);
    }

    void annotated(Object o) {
        switch (o) {
            case @Marker _ -> {}
        }
    }

    void modified(Object o) {
        switch (o) {
            case Pair(_, @Marker final _) -> {}
            case final _ -> {}
        }
    }
}
