class TypeOperandRecovery {
    void f() {
        Object ref = int::new;
        Object literal = int @A [].class;
        Object value = @A C.field;
    }
}
