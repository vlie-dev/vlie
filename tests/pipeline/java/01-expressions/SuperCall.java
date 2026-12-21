class Base {
    int value() { return 0; }
    String name() { return "Base"; }
}

class Child extends Base {
    int value() { return super.value() + 1; }
    String name() { return "Child:" + super.name(); }
}
