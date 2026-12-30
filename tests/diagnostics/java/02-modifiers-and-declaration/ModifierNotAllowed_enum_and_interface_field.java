//! verdict: javac 27.0.1.1 reject h=23be37bc30ec771b compiler.err.mod.not.allowed.here@2:10 compiler.err.mod.not.allowed.here@6:17
abstract enum F { A }
//~^ J02010 abstract-enum

interface K {
    private int x = 1;
//~^ J02010 private-interface-field
}
