class Base {
    Base() {}
    Base(int x) {}
}

class Derived extends Base {
    Derived() {
        <String>super();
    }

    Derived(int x) {
        <String>super(x);
    }
}
