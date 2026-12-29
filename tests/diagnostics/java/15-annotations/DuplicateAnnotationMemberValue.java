//! verdict: javac 27.0.1.1 reject h=712a0ba9dc1e7488 compiler.err.duplicate.annotation.member.value@8:26
@interface Range {
    int min();

    int max();
}

@Range(min = 1, max = 2, min = 3)
//                       ^ J15012 element-given-twice
class Bounded {}
