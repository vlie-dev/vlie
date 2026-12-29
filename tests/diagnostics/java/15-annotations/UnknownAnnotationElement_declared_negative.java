//! tests: J15035 declared-element
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2bfd395a260232a5
@interface Range { int min() default 0; int max() default 9; }
class Holder {
    @Range(min = 1, max = 2) void both() {}
    @SuppressWarnings(value = "unchecked") void library() {}
}
