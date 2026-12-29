//! tests: J21003 declaration-resets-each-iteration
//! expect: none
//! verdict: javac 27.0.1.1 accept h=01fa2e6cef755fab
class T {
    boolean c() { return true; }
    void use(int i) {}

    void exitedByBreak() { final int x; while (true) { x = 1; break; } }
    void loopLocalOnce() { while (c()) { final int y; y = 1; } }
    void bothBranches() { int z; if (c()) z = 1; else z = 2; Runnable r = () -> use(z); }
    void forEachVariable(java.util.List<Integer> l) { for (int s : l) { Runnable r = () -> use(s); } }
    void loopLocalCaptured() { while (c()) { int v; v = 1; Runnable r = () -> use(v); } }
    void loopLocalInitialized() { for (int t = 0; t < 3; t++) { final int y = t; Runnable r = () -> use(y); } }
}
