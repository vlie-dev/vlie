//! tests: J20001 case-label-after-abrupt-try
//! expect: none
//! verdict: javac 27.0.1.1 accept h=25bb14e979d9ea81
// JLS 14.21: a statement bearing a `case` label is reachable whenever the
// switch is. The preceding group here completes abruptly on every path (both
// the try body and its catch return), which must not make `case 3` dead.
class T {
    static Object find(int v) { return null; }
    static Object handle(int v) { return null; }
    static Object other(int v) { return null; }
    Object f(int kind, int value) {
        switch (kind) {
        case 1:
            return find(value);
        case 2:
            try {
                return find(value);
            } catch (RuntimeException e) {
                return handle(value);
            }
        case 3:
            return other(value);
        }
        return null;
    }
}
