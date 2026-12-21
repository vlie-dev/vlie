class Outer {
    class Inner {}
}

class Sub extends Outer.Inner {
    Sub(Outer o) {
        o.super();
    }

    <T> Sub(T t, Outer o) {
        <T>this(o);
    }

    Sub() {
        this(new Outer());
        this.<String>m();
        super.<String>n();
    }

    <T> void m() {}

    <T> void n() {}
}
