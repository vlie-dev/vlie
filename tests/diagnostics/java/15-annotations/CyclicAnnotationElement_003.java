//! verdict: javac 25.0.5 reject h=16c918013bbc5833 compiler.err.cyclic.annotation.element@2:24
@interface Self { Self next(); int other(); }
               // ^^^^ J15001 own-type-element
