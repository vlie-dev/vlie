;; SPDX-FileCopyrightText: 2026 Vlie Development Team
;; SPDX-License-Identifier: Apache-2.0
(component
  (import "vlie:ext/types@2.0.0" (instance))
  (type $resolve (func (param "reference" u32) (result (option string))))
  (import "vlie:ext/semantic@2.0.0" (instance $semantic
    (export "resolve" (func (type $resolve)))))
  (core module $memory
    (memory (export "memory") 1)
    (func (export "realloc") (param i32 i32 i32 i32) (result i32) i32.const 32))
  (core instance $mem (instantiate $memory))
  (core func $resolve (canon lower (func $semantic "resolve")
    (memory (core memory $mem "memory")) (realloc (core func $mem "realloc"))))
  (core module $caller
    (import "host" "resolve" (func $resolve (param i32 i32)))
    (func $start
      i32.const 0 i32.const 0 call $resolve
      i32.const 1 i32.const 0 call $resolve)
    (start $start))
  (core instance (instantiate $caller (with "host" (instance (export "resolve" (func $resolve)))))))
