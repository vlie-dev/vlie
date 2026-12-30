//! expect: none
// ===== file: other/Other.kt =====
package other

class Inv<T>
class T
// ===== file: model/Model.kt =====
package model

open class Base<T>
class Inv<T> : Base<other.Inv<List<T>>>()
class Wrapper<T> : Base<Wrapper<List<other.T>>>()
