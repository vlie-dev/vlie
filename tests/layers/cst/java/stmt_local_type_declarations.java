class C {
    void m() {
        class Outer {
    void method() {
        class Local {}
        abstract class AbstractLocal {}
        final class FinalLocal {}
        interface LocalInterface {}
        enum LocalEnum { A, B }
        record LocalRecord(int x) {}
    }
}
    }
}
