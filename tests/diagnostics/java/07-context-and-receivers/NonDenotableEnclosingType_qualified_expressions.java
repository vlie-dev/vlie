//! verdict: javac 27.0.1.1 reject h=bde8dc2aba366c3e compiler.err.enclosing.class.type.non.denotable@9:13 compiler.err.enclosing.class.type.non.denotable@11:12 compiler.err.enclosing.class.type.non.denotable@13:9 compiler.err.enclosing.class.type.non.denotable@16:9
class Box<T> { class Cell {} }
class Sub<T> extends Box<String> {}
class Sub2<T> extends Box<T> {}
class C {
    Box<?> field;
    Box<?> get() { return null; }
    void m(Sub<?> sub, Sub2<?> sub2, Box<?>[] boxes, Box<Box<?>> nested) {
        this.field.new Cell() {};
//~^ J07018 captured-field-enclosing-type
        get().new Cell() {};
//~^ J07018 captured-call-enclosing-type
        ((Box<?>) null).new Cell() {};
//~^ J07018 captured-cast-enclosing-type
        sub.new Cell() {};
        sub2.new Cell() {};
//~^ J07018 captured-inherited-enclosing-type
        boxes[0].new Cell() {};
        nested.new Cell() {};
    }
}
