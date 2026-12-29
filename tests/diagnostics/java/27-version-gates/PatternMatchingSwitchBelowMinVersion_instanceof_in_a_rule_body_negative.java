//! release: 17
//! tests: J27006 instanceof-in-a-rule-body
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c028063991de2914
// Condition: at release 17, an `instanceof` type pattern inside a switch
// rule's body and inside a switch statement group's body is an `instanceof`
// pattern, available from release 16, and no case pattern, as jetty's
// `case EXTRA_CLASS_PATH_ATTRIBUTE -> { if (value instanceof String str) ... }`.
class Bodies {
    void rule(String key, Object value) {
        switch (key) {
            case "a" -> {
                if (value instanceof String str) {
                    System.out.println(str);
                }
            }
            default -> {}
        }
    }

    void group(String key, Object value) {
        switch (key) {
            case "a":
                if (value instanceof Integer i) {
                    System.out.println(i);
                }
                break;
            default:
                break;
        }
    }
}
