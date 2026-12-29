//! tests: K13015 type-parameter
class Holder<T> : T //~ K13015 type-parameter

interface Wrapper<T> : T //~ K13015 type-parameter
