//! release: 8
// The branch that tests a's null value reaches the receiver only through
// a normally completing statement or one of its own jumps.
class JavaJumpExits {
    boolean run() { return true; }
    JavaJumpExits make() { return this; }

    void empty(JavaJumpExits a) {
        if (a == null) { }
        a.run();
    }
    void whileMayExit(JavaJumpExits a) {
        if (a == null) { while (run()) { } }
        a.run();
    }
    void doMayExit(JavaJumpExits a) {
        if (a == null) { do { } while (run()); }
        a.run();
    }
    void forMayExit(JavaJumpExits a) {
        if (a == null) { for (int i = 0; i < 3; i++) { } }
        a.run();
    }
    void loopBreak(JavaJumpExits a) {
        if (a == null) { while (true) { if (run()) break; } }
        a.run();
    }
    void endlessLoop(JavaJumpExits a) {
        if (a == null) { while (true) { } }
        a.run();
    }
    void innerBreak(JavaJumpExits a) {
        if (a == null) { for (;;) { while (true) { break; } } }
        a.run();
    }
    void returns(JavaJumpExits a) {
        if (a == null) { return; }
        a.run();
    }
    void blockBreakOrReturn(JavaJumpExits a) {
        if (a == null) { l: { if (run()) break l; return; } }
        a.run();
    }
    void blockBreak(JavaJumpExits a) {
        if (a == null) { l: { break l; } }
        a.run();
    }
    void breakThroughFinally(JavaJumpExits a) {
        if (a == null) { l: { try { break l; } finally { run(); } } }
        a.run();
    }
    void finallyReturns(JavaJumpExits a) {
        if (a == null) { l: { try { break l; } finally { return; } } }
        a.run();
    }
    void breakLoopAndBlock(JavaJumpExits a) {
        if (a == null) { l: { while (true) { break l; } } }
        a.run();
    }
    void blockReturns(JavaJumpExits a) {
        if (a == null) { l: { return; } }
        a.run();
    }
    void switchBreak(JavaJumpExits a) {
        if (a == null) { switch (3) { case 1: break; default: return; } }
        a.run();
    }
    void emptySwitch(JavaJumpExits a) {
        if (a == null) { l: { switch (3) { } break l; } }
        a.run();
    }
    void defaultBreak(JavaJumpExits a) {
        if (a == null) { switch (3) { default: if (run()) break; return; } }
        a.run();
    }
    void defaultReturn(JavaJumpExits a) {
        if (a == null) { switch (3) { default: return; } }
        a.run();
    }
    void mayMiss(JavaJumpExits a) {
        if (a == null) { switch (3) { case 1: return; } }
        a.run();
    }
    void defaultFallsThrough(JavaJumpExits a) {
        if (a == null) { switch (3) { default: run(); case 1: return; } }
        a.run();
    }

    // Writes before a jump invalidate the earlier non-null check.
    void writeThenBreak(JavaJumpExits a) {
        if (a == null) return;
        l: { a = make(); break l; }
        a.run();
    }
    void writeThenMaybeBreak(JavaJumpExits a) {
        if (a == null) return;
        l: { a = make(); if (run()) break l; }
        a.run();
    }
    void writeOnEverySwitchExit(JavaJumpExits a) {
        if (a == null) return;
        switch (3) { case 1: a = make(); break; default: a = make(); break; }
        a.run();
    }
    void keepOnEverySwitchExit(JavaJumpExits a) {
        if (a == null) return;
        switch (3) { case 1: break; default: run(); break; }
        a.run();
    }
}
