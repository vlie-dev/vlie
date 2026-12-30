//! tests: J09010 beside-suppression-annotation
//! xlint: rawtypes
//! release: 17
//! expect: none
//! verdict: javac 27.0.1.1 accept h=923c15415e13180d
import java.util.List;

class Names {
    static final String RAW = "rawtypes";
    static final String HALF = "types";
}

class Constants {
    static final String OWN = Names.RAW;

    @SuppressWarnings(OWN) List constant;
    @SuppressWarnings({"unchecked", Names.RAW}) List inBraces;
    @SuppressWarnings("raw" + Names.HALF) List concatenated;
    @SuppressWarnings("\162awtypes") List octalEscape;
    @SuppressWarnings("rawtype\u0073") List unicodeEscape;
    @SuppressWarnings(value = ("rawtypes")) List parenthesized;
    @SuppressWarnings("""
        rawtypes""") List textBlock;

    void local() {
        final String name = "rawtypes";
        @SuppressWarnings(name) List local = null;
    }

    @SuppressWarnings(OWN)
    static class Nested<T extends List> {
        List member;
    }
}
