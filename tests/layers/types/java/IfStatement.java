class IfStatement {
    int simple(int x) { if (x > 0) return 1; return 0; }
    int with_else(int x) { if (x > 0) return 1; else return 0; }
    int chain(int x) { if (x > 0) return 1; else if (x < 0) return -1; else return 0; }
}
