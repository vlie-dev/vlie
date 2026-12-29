//! release: 17
//! tests: J10002 overloaded-reference-unboxes-and-widens
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a91d80a6a41bcb29
class OverloadedReferenceUnboxesAndWidens {
    interface Call<A, T, R> { R apply(A receiver, T arg); }
    static <T, R> R invoke(Call<OverloadedReferenceUnboxesAndWidens, T, R> call, T arg) {
        return null;
    }
    Long method(long value) { return value; }
    Long method(String value) { return 0L; }
    Long boxed(Integer value) { return invoke(OverloadedReferenceUnboxesAndWidens::method, value); }
    Long primitive(int value) { return invoke(OverloadedReferenceUnboxesAndWidens::method, value); }
}
