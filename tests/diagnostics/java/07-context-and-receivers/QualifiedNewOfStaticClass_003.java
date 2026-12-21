//! verdict: javac 25.0.5 reject h=57cde5cfae9f839e compiler.err.qualified.new.of.static.class@4:30
class Container {
    static class Entry {}
    void make(Container c) { c.new Entry(); }
                          // ^^^^^^^^^^^^^ J07004 static-member-class
    void ok() { new Container.Entry(); }
}
