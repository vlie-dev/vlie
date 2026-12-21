//! verdict: javac 25.0.5 reject h=dec08792b44c8698 compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@5:5 compiler.err.types.incompatible(compiler.misc.incompatible.abstract.default,-)@9:5 compiler.err.types.incompatible(compiler.misc.incompatible.abstract.default,-)@11:21 compiler.err.types.incompatible(compiler.misc.incompatible.diff.ret,-)@16:5
class Shapes {
    interface Drawn { default void draw() { } }
    interface Printed { default void draw() { } }
    interface Both extends Drawn, Printed { }
//~^ J13010 interface-inherits-unrelated-defaults

    interface Sized { void draw(); }
    interface Mixed extends Drawn, Sized { }
//~^ J13010 interface-inherits-default-and-abstract
    abstract static class Partial implements Drawn, Sized { }
//~^ J13010 abstract-class-inherits-default-and-abstract

    interface Counted { int size(); }
    interface Measured { long size(); }
    interface Sizes extends Counted, Measured { }
//~^ J13010 interface-inherits-incompatible-returns
}
