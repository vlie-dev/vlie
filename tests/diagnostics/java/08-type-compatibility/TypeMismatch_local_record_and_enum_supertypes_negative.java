//! tests: J08001 local-record-and-enum-supertypes
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d90d6dd3a94860f5
// A local record extends `Record` (JLS 8.10) and a local enum `Enum` of
// itself (JLS 8.9), as member ones do: checkstyle's `Record foo() { record
// MyMethodRecord(String s) {} return new MyMethodRecord(".."); }`.
class LocalSupertypes {
    Record record() {
        record Local(String s) {}
        return new Local("x");
    }

    Enum<?> constant() {
        enum Color { RED }
        return Color.RED;
    }

    int ordinal() {
        enum Size { SMALL, LARGE }
        return Size.LARGE.compareTo(Size.SMALL);
    }
}
