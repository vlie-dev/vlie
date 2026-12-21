class EmptyStatement {
    void if_empty(Object value) {
        if (value instanceof String s);
    }

    void loop_empty(int x) {
        while (x-- > 0);
    }

    void for_empty(int x) {
        for (; x > 0; x--);
    }
}
