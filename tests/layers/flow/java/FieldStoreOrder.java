class FieldStoreOrder {
    int value;

    int compute() {
        return 1;
    }

    void assign() {
        this.value = compute();
    }
}
