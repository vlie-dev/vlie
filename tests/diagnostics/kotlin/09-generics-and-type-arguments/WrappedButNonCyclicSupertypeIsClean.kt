//! expect: none
open class Box<T>
class Wrapper<T> : Box<Box<T>>()
