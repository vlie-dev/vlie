//! tests: J22001 unconditional-type-pattern
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9bb7a3f35dce1c14
class T {
    int a(Object o) {
        return switch (o) {
            case String t -> 1;
            case Object t -> 2;
        };
    }
    int b(Integer i) {
        return switch (i) {
            case 1 -> 1;
            case Integer t -> 2;
        };
    }
    int c(CharSequence s) {
        return switch (s) {
            case CharSequence t when t.isEmpty() -> 1;
            case Object t -> 2;
        };
    }
}
