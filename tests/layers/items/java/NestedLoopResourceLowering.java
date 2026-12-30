class NestedLoopResourceLowering {
    static int value(int x) { return x; }

    int run(int n, AutoCloseable resource, AutoCloseable second) throws Exception {
        int[][] rows = {{1, 2}, {3}};
        java.util.function.IntUnaryOperator adjust = x -> x + n;
        int total = 0;
        for (int i = 0; i < rows.length; i++) {
            for (int item : rows[i]) {
                total += adjust.applyAsInt(value(item));
            }
        }
        while (total > n) total--;
        do { total++; } while (total < n);
        try (resource; second) {
            total += value(n);
        } catch (RuntimeException ex) {
            total = -1;
        } finally {
            total++;
        }
        return switch (total) {
            case 0 -> rows[0][0];
            default -> total;
        };
    }
}
