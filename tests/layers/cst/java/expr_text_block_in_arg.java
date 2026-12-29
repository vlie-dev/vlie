class TextBlockInArg {
    static void assertReasonContains(String expected) {}

    void assertions() {
        assertReasonContains("""
                @DisabledIf("method") evaluated to false""");
    }

    void content() {
        String s = """
                -----BEGIN CERTIFICATE-----
                ...
                -----END CERTIFICATE-----""";
    }
}
