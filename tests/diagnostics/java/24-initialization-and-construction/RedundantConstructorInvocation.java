//! verdict: javac 27.0.1.1 reject h=762962ce2a4f05ab compiler.err.redundant.superclass.init@7:13 compiler.err.redundant.superclass.init@13:14
class Twice {
    Twice(int n) {}

    Twice() {
        this(1);
        this(2);
//      ^ J24009 second-this-call
    }

    Twice(String s) {
        super();
        super();
//      ^ J24009 second-super-call
    }
}
