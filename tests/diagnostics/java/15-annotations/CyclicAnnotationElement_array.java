//! verdict: javac 27.0.1.1 reject h=c9d7efded716b863 compiler.err.cyclic.annotation.element@2:20
@interface A { A[] value(); }
               // ^ J15001 array-component-cycle
