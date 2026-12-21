class Instanceof {
    boolean check(Object o) { return o instanceof String; }
    int check_bind(Object o) { return o instanceof String s ? s.length() : 0; }
}
