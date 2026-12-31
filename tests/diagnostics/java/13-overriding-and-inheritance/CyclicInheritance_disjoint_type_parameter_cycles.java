//! tests: J13001 type-variables-bounded-by-each-other
//! varies: a path into one cycle and a second independent cycle
//! verdict: javac 27.0.1.1 reject h=a3cf9d1fc0809ba4 compiler.err.cyclic.inheritance@4:22 compiler.err.cyclic.inheritance@6:22 compiler.err.cyclic.inheritance@9:25
class SeparateCycles<Leading extends B, A extends B, B extends A,
    //~^ J13001 type-variables-bounded-by-each-other
                     C extends D, D extends C> {}
    //~^ J13001 type-variables-bounded-by-each-other

class IntersectionCycle<T extends Object & T> {}
//~^ J13001 type-variables-bounded-by-each-other
