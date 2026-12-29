//! verdict: javac 27.0.1.1 reject h=bdd1cc2c01b9fda6 compiler.err.does.not.override.abstract@2:76
interface Shape { double area(); } abstract class Base implements Shape {} class Circle extends Base {}
                                                                        // ^^^^^^^^^^^^ J13008 through-abstract-superclass
