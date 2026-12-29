class Switch {
    int literal(int x) { switch (x) { case 1: return 10; case 2: return 20; default: return 0; } }
    int type_pattern(Object o) { switch (o) { case String s: return s.length(); default: return 0; } }
    void arrow_throw(String s) { switch (s) { case "a" -> testPublic(); case "b" -> throw new RuntimeException(); default -> testBadData(); } }
    void testPublic() {}
    void testBadData() {}
}
