//! tests: J21001 record-component-left-unassigned
//! tests: J21006 component-field-assigned-in-compact-constructor
//! verdict: javac 27.0.1.1 reject h=5d71c400eeb1601f compiler.err.var.might.not.have.been.initialized@7:5 compiler.err.non.canonical.constructor.invoke.another.constructor@11:5 compiler.err.var.might.not.have.been.initialized@13:5 compiler.err.var.might.not.have.been.initialized@18:27 compiler.err.cant.assign.val.to.var@25:17 compiler.err.var.might.not.have.been.initialized@27:5 compiler.err.var.might.not.have.been.initialized@34:13
record Range(int low, int high) {
    Range(int low, int high) {
        this.low = low;
    } //~ J21001
}

record Name(String text) {
    Name(CharSequence text) { //~ J14026
        super();
    } //~ J21001
}

record Size(int value) {
    Size {
        int doubled = this.value; //~ J21001
    }
}

record Part(int value) {
    Part {
        if (value > 0) {
            this.value = value; //~ J21006
        }
    } //~ J21001
}

class Outer {
    void run() {
        record Local(int value) {
            Local(int value) {
            } //~ J21001
        }
    }
}
