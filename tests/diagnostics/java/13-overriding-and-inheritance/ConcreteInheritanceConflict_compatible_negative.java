//! tests: J13010 substitutable-return-types
//! tests: J13010 one-interface-overrides-the-other
//! tests: J13010 superclass-method-wins-over-interfaces
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b8502db3f208de27
class Shapes {
    interface Named { Object name(); }
    interface Titled { String name(); }
    interface Both extends Named, Titled { }

    interface Drawn { default void draw() { } }
    interface Redrawn extends Drawn { void draw(); }
    interface Again extends Drawn, Redrawn { }

    abstract static class Base { public abstract void draw(); }
    abstract static class Child extends Base implements Drawn { }

    interface Run { void go(); }
    interface Risky { void go() throws Exception; }
    interface Either extends Run, Risky { }
}
