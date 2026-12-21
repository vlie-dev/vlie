//! expect: none
interface Readable

interface Writable

open class Base

class File : Base(), Readable, Writable
