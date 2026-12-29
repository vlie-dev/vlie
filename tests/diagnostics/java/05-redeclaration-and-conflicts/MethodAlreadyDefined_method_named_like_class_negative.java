//! tests: J05007 method-named-like-its-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c1fdbba8e4b70892
// A constructor isn't a member method (JLS 8.8), so a method named like its
// class, with the constructor's parameter types, declares no second one.
class Widget {
    public Widget() {}

    public void Widget() {}

    Widget(int size) {}

    int Widget(int size) {
        return size;
    }
}
