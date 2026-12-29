//! tests: J08001 char-constant-boxed-to-byte-or-short
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a5c90ab69dffa392
// JLS 5.2: a constant expression of type `byte`, `short`, `char` or `int`
// narrows to the `byte`, `short` or `char` it fits and boxes to `Byte`,
// `Short` or `Character` (spring's `StompEncoder`'s `Byte LINE_FEED_BYTE =
// '\n'`).
class Encoder {
    static final char COLON = ':';
    static final short SMALL = 65;

    private static final Byte LINE_FEED_BYTE = '\n';
    private static final Byte COLON_BYTE = COLON;
    private static final Short LETTER = 'a';
    private static final Character FROM_SHORT = SMALL;
    private static final Character FROM_INT = 65;
    private static final Byte FROM_CAST = (char) 10;
}
