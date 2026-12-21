class AllPatterns {
    int add(int a, int b) { return a + b; }
    boolean check(Object o) { return o instanceof String s && s.length() > 0; }
    int lookup(int k) { switch (k) { case 1: return 10; case 2: return 20; default: return -1; } }
}
