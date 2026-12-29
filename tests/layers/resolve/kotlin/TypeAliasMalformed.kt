// ===== file: a/Dup.kt =====
package a

class Dup

// ===== file: b/Dup.kt =====
package b

class Dup

// ===== file: p/Malformed.kt =====
package p

import a.*
import b.*

typealias MissingTarget = NoSuchType
typealias AmbiguousStar = Dup
typealias MissingInArg = List<NoSuchType>
