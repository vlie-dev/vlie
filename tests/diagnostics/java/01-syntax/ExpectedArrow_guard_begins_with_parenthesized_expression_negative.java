//! tests: J01010 guard-begins-with-parenthesized-expression
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6cc7ff15097c2a53
// JLS 14.11.1: a `when` guard is an expression, and an expression in
// parentheses before `->` is a parenthesized operand followed by the switch
// arrow, never a lambda, whether negated, wrapped once more, cast, or the
// left operand of `&&`, `>` or `?:`. Two parenthesized comparisons joined by
// an operator, `(a < b) == (b > a)`, read no type argument list across `)`.
class C {
    int negated(Object o) {
        return switch (o) {
            case String t when !(o instanceof String s) -> 0;
            default -> 1;
        };
    }

    int wrapped(Object o) {
        return switch (o) {
            case String t when (!(o instanceof String s)) -> 0;
            default -> 1;
        };
    }

    int parenthesized(Object o, boolean b) {
        return switch (o) {
            case String t when (b) -> 0;
            default -> 1;
        };
    }

    int leftOperand(Object o, boolean b) {
        switch (o) {
            case String t when (b) && t.isEmpty() -> {
                return 0;
            }
            default -> {
                return 1;
            }
        }
    }

    int castOperand(Object o) {
        return switch (o) {
            case String t when ((Object) t) instanceof String u -> u.length();
            case Integer t when (t) > 2 -> 1;
            default -> 0;
        };
    }

    int conditionalCondition(Object o, boolean b) {
        return switch (o) {
            case String t when (b) ? true : false -> 0;
            default -> 1;
        };
    }

    int joinedComparisons(Object o, int a, int b) {
        return switch (o) {
            case String s when (a < b) == (b > a) -> 1;
            case Integer i when (a < b) && (b > a) -> 2;
            case Long l when (a < b) || (b > a) -> 3;
            case Short h when (a < b) != (b > a) -> 4;
            case Byte y when (a < b) ? (b > a) : false -> 5;
            default -> 0;
        };
    }

    int colonCase(Object o, boolean b) {
        switch (o) {
            case String t when (b):
                return 0;
            default:
                return 1;
        }
    }
}
