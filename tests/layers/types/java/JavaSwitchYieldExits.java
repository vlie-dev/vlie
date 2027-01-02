//! release: 14
class JavaSwitchYieldExits {
    boolean run() { return true; }
    JavaSwitchYieldExits make() { return this; }

    void arrowWrite(JavaSwitchYieldExits a) {
        if (a == null) return;
        switch (3) { case 1 -> { a = make(); break; } default -> a = make(); }
        a.run();
    }
    void writeThenYield(JavaSwitchYieldExits a) {
        if (a == null) return;
        int i = switch (3) {
            case 1 -> { a = make(); yield 1; }
            default -> { a = make(); yield 2; }
        };
        a.run();
    }
    void defaultOnlyYields(JavaSwitchYieldExits a) {
        int i = switch (3) { default -> { if (a == null) throw new Error(); yield 1; } };
        a.run();
    }
    void allCasesYield(JavaSwitchYieldExits a, java.time.DayOfWeek choice) {
        int i = switch (choice) {
            case MONDAY, TUESDAY, WEDNESDAY -> { if (a == null) throw new Error(); yield 1; }
            case THURSDAY, FRIDAY, SATURDAY, SUNDAY -> { if (a == null) throw new Error(); yield 2; }
        };
        a.run();
    }

    long standaloneYield(int n) {
        return (switch (n) { case 1 -> { yield 1; } default -> { yield 2L; } }) + 1L;
    }

    Object polyYield(int n) {
        return switch (n) { case 1 -> { yield "text"; } default -> { yield 2; } };
    }

    void accept(long value) {}

    void invocationYield(int n) {
        accept(switch (n) { default -> { yield 1; } });
    }
}
