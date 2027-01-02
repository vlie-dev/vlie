class LocalCallableTargets {
    void f() {
        class Local {
            int value;
            Local(int n) { value = n; }
        }
        Local item;
        item = new Local(1);
        item.value = 2;
        record Point(int x) {}
        Point point = new Point(1);
        int n = point.x();
        enum Shade {
            ONE(LocalCallableTargets.seed());
            Shade(int value) {}
        }
    }
    static int seed() { return 1; }
}
