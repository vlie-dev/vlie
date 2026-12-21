class ForEachVariants {
    @SuppressWarnings("unused")
    void annotatedVar(Iterable<Object> iterable) {
        for (@SuppressWarnings("unused") Object obj : iterable) {}
    }

    void finalVar(int[] values) {
        for (final int x : values) {
            System.out.println(x);
        }
    }

    void inlineArray() {
        for (int d : new int[] {+1, 0, -1}) {
            System.out.println(d);
        }
    }

    void finalInlineArray() {
        for (final int startIndex : new int[] {0, 3, 5}) {
            System.out.println(startIndex);
        }
    }
}
