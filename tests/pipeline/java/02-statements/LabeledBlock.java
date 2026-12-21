class LabeledBlock {
    int search(int[] xs, int target) {
        outer: {
            for (int i = 0; i < xs.length; i++) {
                if (xs[i] == target) break outer;
            }
            return 0;
        }
        return 1;
    }
}
