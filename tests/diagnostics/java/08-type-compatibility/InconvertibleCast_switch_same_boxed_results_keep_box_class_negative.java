//! expect: none
//! tests: J08007 switch-same-boxed-results-keep-box-class
//! verdict: javac 27.0.1.1 accept h=c059fa1ba5b150d9
// A standalone switch expression (here a `var` initializer) whose results are the same wrapper class has
// that wrapper type, as a conditional does, so casting it to a type variable
// is legal. The null check narrows `b` non-null, so the two results differ in
// nullability only.
class Pick {
    static <T> T pick(Boolean b, int k) {
        if (b == null) {
            return null;
        }
        var r = switch (k) {
            case 0 -> Boolean.FALSE;
            default -> b;
        };
        return (T) r;
    }
}
