// ===== file: dep/Types.kt =====
package dep

class RenamedTarget
class StarTarget
class QualTarget

// ===== file: base/Base.kt =====
package base

open class Base {
    class InheritedMember
}

// ===== file: decl/Aliases.kt =====
package decl

import dep.RenamedTarget as RT
import dep.*
import base.Base

class Box<T>
class Shadowed

typealias ViaRenamed = RT
typealias ViaStar = StarTarget
typealias ViaDefault = String
typealias ViaQualified = dep.QualTarget
typealias ViaParam<Shadowed> = Box<Shadowed>

class Sub : Base() {
    class NestedMember
    typealias ViaNested = NestedMember
    typealias ViaInherited = InheritedMember
}

// ===== file: user/Use.kt =====
package user

import decl.ViaRenamed
import decl.ViaStar
import decl.ViaDefault
import decl.ViaQualified
import decl.ViaParam
import decl.Sub

class RT
class StarTarget
class String
class NestedMember
class InheritedMember

typealias UseRenamed = ViaRenamed
typealias UseStar = ViaStar
typealias UseDefault = ViaDefault
typealias UseQualified = ViaQualified
typealias UseParam = ViaParam<Int>
typealias UseNested = Sub.ViaNested
typealias UseInherited = Sub.ViaInherited
