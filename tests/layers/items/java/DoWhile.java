class DoWhile {
    int next_power(int n) {
        int p = 1;
        do {
            p *= 2;
        } while (p < n);
        return p;
    }
}
