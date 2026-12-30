//! tests: J05016 early-construction-capture
//! expect: none
//! verdict: javac 27.0.1.1 accept h=48cc162d727f3eaa
class Outer {
    int field;
    static class Holder { Outer this$0; Holder(Object o) {} }
    class SuperArg extends Holder {
        SuperArg() { super(new Object() { Object c = Outer.this; }); }
    }
    class ThisArg extends Holder {
        ThisArg() { this(new Object() { int c = field; }); }
        ThisArg(Object o) { super(o); }
    }
    class Prologue extends Holder {
        Prologue() {
            class Local { int c = field; }
            super(new Local());
        }
    }
}
