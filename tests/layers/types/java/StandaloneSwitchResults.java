//! release: 14
class StandaloneSwitchResults {
    void check(int n, Byte b, Short s, Boolean flag) {
        var first = switch (n) {
            case 0 -> { yield null; }
            case 1 -> { yield 1; }
            default -> { yield 2L; }
        };
        var second = switch (n) {
            case 0 -> { yield 2L; }
            case 1 -> { yield 1; }
            default -> { yield null; }
        };
        first.longValue();
        second.longValue();
        var numeric = switch (n) { case 0 -> b; case 1 -> s; default -> 3L; };
        var narrow = switch (n) { case 0 -> b; case 1 -> 2; default -> 3; };
        var wrappers = switch (n) { case 0 -> flag; default -> Boolean.FALSE; };
        var booleans = switch (n) { case 0 -> flag; default -> true; };
        var mixedBoolean = switch (n) { case 0 -> true; case 1 -> 1; default -> null; };
        if (switch (n) { default -> true; }) {}
        if (switch (n) { default -> { yield true; } }) {}
        boolean assignment = switch (n) { default -> { yield true; } };
    }
}
