//! tests: J21001 constructor-leaves-second-field
//! verdict: javac 27.0.1.1 reject h=3253317b7a7e831f compiler.err.var.might.not.have.been.initialized@17:5
class Initialized {
    final int left, right;

    Initialized() {
        left = 1;
        right = 2;
    }
}

class PartiallyInitialized {
    final int left, right;

    PartiallyInitialized() {
        left = 1;
    }
//~^ J21001 constructor-leaves-second-field
}
