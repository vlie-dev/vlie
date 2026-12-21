//! verdict: javac 25.0.5 reject h=b0c826b934518f1c compiler.err.cant.inherit.from.final@2:43
final class Base {} class Derived extends Base {}
                                       // ^^^^ J13011 final-source-class
