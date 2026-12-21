class SwitchExpression {
    int arrow_form(int x) {
        return switch (x) {
            case 1, 2 -> 10;
            case 3 -> 30;
            default -> 0;
        };
    }

    int block_yield(int x) {
        return switch (x) {
            case 1 -> 10;
            default -> { yield x * 2; }
        };
    }
}
