//! verdict: javac 27.0.1.1 reject h=81d0e0b16979c94c compiler.err.var.might.already.be.assigned@5:9
class K {
    final int x;
    {
        x = 2;
//      ^^^^^ J21002 initializer-assigns-field-assigned-in-prologue
    }

    K(int a) {
        x = a;
        super();
    }
}
