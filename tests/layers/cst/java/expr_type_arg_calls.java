class TypeArgCalls {
    void method() {
        this.<Integer>genericMethod();
    }
    <T> void genericMethod() {}
}
