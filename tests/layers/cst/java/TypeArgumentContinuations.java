//! cst: full
class TypeArgumentContinuations {
    Object comparisons = a < b > c;
    Object shifts = a < b >> c[0] || a < b >>> c[0];
    Object calls = this.<Box<Box<String>>>value();
    Object reference = Box<String>.Inner<Integer>::get;
}
