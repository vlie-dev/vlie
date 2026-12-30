//! tests: J05005 local-redeclared-in-later-group
//! verdict: javac 27.0.1.1 reject h=96ae0a16ce0aeb79 compiler.err.already.defined(-,kindname.variable)@10:25 compiler.err.already.defined(-,kindname.variable)@19:28
// JLS 6.3, 6.4: a local declared in a switch group is in scope in the rest
// of the switch block, so a later group may not declare one of its name,
// in its statements or in a block among them.
class C {
    void statement(int k) {
        switch (k) {
            case 1: int x = 0; break;
            case 2: int x = 1; break;
//~^ J05005 local-redeclared-in-later-group
            default: break;
        }
    }

    void block(int k) {
        switch (k) {
            case 1: int x = 0; break;
            default: { int x = 1; break; }
//~^ J05005 local-redeclared-in-later-group
        }
    }

    void earlierBlock(int k) {
        switch (k) {
            case 1: { int x = 0; break; }
            default: int x = 1; break;
        }
    }
}
