//! release: 17
//! tests: J27014 null-rule-body
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5b9c682372f1dece
// Condition: at release 17, a switch rule's body is `null`, after its `->`,
// which is an expression and no `case null` label, as jetty's
// `default -> null;` is.
class Rules {
    String pick(int status, String method) {
        return switch (status) {
            case 302 -> method;
            case 0 -> null;
            default -> null;
        };
    }

    Object cast(Object value) {
        if (value instanceof String str) {
            return str;
        }
        return null;
    }
}
