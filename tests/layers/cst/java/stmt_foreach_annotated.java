class C {
    void m() {
        class ForeachAnnotated {
    void m(java.util.List<String> list) {
        for (@Deprecated var v : list) {}
        for (@A final String s : list) {}
    }
}
    }
}
@interface A {}
