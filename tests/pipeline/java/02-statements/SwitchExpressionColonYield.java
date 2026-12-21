class SwitchExpressionColonYield {
    boolean simple(int x) {
        return switch (x) {
            case 0: yield true;
            default: yield false;
        };
    }

    int nested(int x) {
        int total = 0;
        while (switch (x) {
            case 0: yield false;
            default: yield x > 0;
        }) {
            total += x;
            x--;
        }
        return total;
    }

    int try_catch(int x) {
        return switch (x) {
            case 0:
                try {
                    yield x + 1;
                } catch (RuntimeException e) {
                    yield -1;
                }
            default:
                yield x;
        };
    }
}
