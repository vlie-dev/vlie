class ModifierPattern {
    void test(Object value) {
        if (value instanceof @Deprecated final String s) {
            System.out.println(s);
        }
    }
}
