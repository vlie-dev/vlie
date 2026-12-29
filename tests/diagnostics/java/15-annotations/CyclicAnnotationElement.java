//! verdict: javac 27.0.1.1 reject h=e02e5735c6ea26ec compiler.err.cyclic.annotation.element@2:18
@interface A { A value(); }
            // ^ J15001 own-type-element
