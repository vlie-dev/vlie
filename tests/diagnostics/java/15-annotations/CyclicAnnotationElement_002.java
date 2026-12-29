//! verdict: javac 27.0.1.1 reject h=5c38a062d4f01041 compiler.err.cyclic.annotation.element@2:18
@interface X { Y y(); } @interface Y { X x(); }
            // ^ J15001
