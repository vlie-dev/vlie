;; SPDX-FileCopyrightText: 2026 Vlie Development Team
;; SPDX-License-Identifier: Apache-2.0
(component
  (core module $m
    (memory 1)
    (data (i32.const 0) "0123456789abcdef"))
  (core instance (instantiate $m)))
