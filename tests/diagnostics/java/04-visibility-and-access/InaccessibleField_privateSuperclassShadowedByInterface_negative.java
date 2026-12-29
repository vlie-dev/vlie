//! tests: J04001 private-superclass-field-shadowed-by-interface
//! expect: none
//! verdict: javac 27.0.1.1 accept h=26187c6b212f116a
class GrandParent {
    @SuppressWarnings("unused")
    private static final String VALUE = "hidden";
}
interface WithField {
    String VALUE = "visible";
}
class Parent extends GrandParent {}
class Child extends Parent implements WithField {
    String read() {
        return VALUE;
    }
}
