//! expect: none
//! verdict: javac 27.0.1.1 accept h=adbcd47b8ec34959
// Record pattern exhaustiveness compares erased record types.
record Box<T>(T value) {}

class RecordPatternErasure {
    int wildcardMatch(Box<String> b) {
        return switch (b) {
            case Box<?>(Object x) -> 1;
        };
    }

    int boundedWildcardMatch(Box<? extends CharSequence> b) {
        return switch (b) {
            case Box<?>(Object x) -> 1;
        };
    }
}
