class HirLoweringStatements {
    void run(Runnable r) {}

    void annotatedTwrAndTrailingArray() throws Exception {
        try (@Deprecated AutoCloseable r = null) {}
        AutoCloseable arr[] = null;
    }

    void forEachAndForUpdate(int[] xs) {
        for (int x : xs) {
            x = x + 1;
        }
        for (final int y : xs) {
            int z = y;
        }
        for (int i = 0; i < 1; run(() -> { int x = 1; })) {}
    }

    void colonSwitchPatternReparent(Object o) {
        switch (o) {
            case Integer i:
                int x = 1;
                break;
            case String s:
                break;
            default:
                break;
        }
    }

    void localClassInits(int k) {
        switch (k) {
            case 1:
                class InSwitch { final int a = 1; }
                break;
        }
        class Local {
            class NestedInLocal { final int b = 2; }
        }
        Object anon = new Object() {
            class NestedInAnon { final int c = 3; }
        };
    }

    enum E {
        ONE { final int d = 4; };
    }
}
