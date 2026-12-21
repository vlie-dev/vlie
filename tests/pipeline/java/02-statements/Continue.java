class Continue {
    int count_positive(int[] xs) {
        int count = 0;
        for (int x : xs) {
            if (x <= 0) continue;
            count++;
        }
        return count;
    }

    int labeled_continue(int[][] matrix) {
        int sum = 0;
        outer:
        for (int[] row : matrix) {
            for (int v : row) {
                if (v < 0) continue outer;
                sum += v;
            }
        }
        return sum;
    }
}
