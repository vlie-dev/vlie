//! tests: J27022 reference-switch-with-preview-on
//! preview: true
//! xlint: preview
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d98a750b03a77a79
class Flags {
    int pick(int n, String s, Object o) {
        if (o instanceof String t) {
            return t.length();
        }
        return switch (n) {
            case 1 -> 1;
            default -> s.length();
        };
    }
}
