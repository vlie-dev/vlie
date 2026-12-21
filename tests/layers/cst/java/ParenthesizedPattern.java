class ParenthesizedPattern {
    void instanceOf(Object value) {
        if (value instanceof (String s) && s.isEmpty()) {
            System.out.println(s);
        }
    }

    String switchExpr(Object value) {
        return switch (value) {
            case (String s) when s.isEmpty() -> s;
            default -> "";
        };
    }
}
