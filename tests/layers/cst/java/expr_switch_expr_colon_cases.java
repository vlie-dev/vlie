class SwitchExprColonCases {
    int m(int x) {
        return switch (x) {
            case 1:
                System.out.println("one");
                yield 1;
            case 2:
                yield 2;
            default:
                yield 0;
        };
    }

    void nested() {
        int r = id(switch (42) {
            case 42: yield 42;
            default: yield 0;
        });
    }

    static int id(int x) { return x; }
}
