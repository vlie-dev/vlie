;;; vlie-input-test.el --- vlie/inputRequest in real clients -*- lexical-binding: t; -*-
;; SPDX-FileCopyrightText: 2026 Vlie Development Team
;; SPDX-License-Identifier: Apache-2.0

;; `cargo xtask editor-test emacs' runs this with a `vlie' on PATH that only
;; asks `vlie/inputRequest' and reports to VLIE_TEST_REPORT.

(require 'ert)
(require 'cl-lib)
(require 'json)
(require 'cc-mode)
(require 'vlie)

(defun vlie-test--report ()
  "What the server has recorded, or nil before it has both answers."
  (let ((file (getenv "VLIE_TEST_REPORT")))
    (when (file-exists-p file)
      (with-temp-buffer
        (insert-file-contents file)
        (let ((report (ignore-errors
                        (json-parse-buffer :object-type 'alist :null-object :null))))
          (when (= 2 (length (alist-get 'answers report)))
            report))))))

(defun vlie-test--ask (start)
  "Call START in a Java file and check both answers of the client it starts.
The first question accepts its default, and the user quits the second."
  (let* ((root (file-truename (make-temp-file "vlie-project" t)))
         (file (expand-file-name "A.java" root))
         (prompts nil))
    (make-directory (expand-file-name ".git" root))
    (write-region "class A {}\n" nil file)
    (cl-letf (((symbol-function 'read-string)
               (lambda (prompt &optional default &rest _)
                 (push (list prompt default) prompts)
                 (if (cdr prompts) (signal 'quit nil) default))))
      (with-current-buffer (find-file-noselect file)
        (java-mode)
        (funcall start root)
        (with-timeout (30 (ert-fail "the questions were not answered"))
          (while (not (vlie-test--report))
            (accept-process-output nil 0.05)))))
    (let ((report (vlie-test--report)))
      (should (eq t (alist-get 'declared report)))
      (should (equal ["Old" :null] (alist-get 'answers report))))
    (should (equal '("Change header: New name: " "Old") (car (last prompts))))))

(ert-deftest vlie-eglot-input-request ()
  (require 'eglot)
  (vlie-test--ask (lambda (_root) (apply #'eglot (eglot--guess-contact)))))

(ert-deftest vlie-lsp-mode-input-request ()
  (skip-unless (locate-library "lsp-mode"))
  (require 'lsp-mode)
  (vlie-test--ask
   (lambda (root)
     (setq lsp-session-file (expand-file-name "session" root)
           lsp-enabled-clients '(vlie)
           lsp-enable-file-watchers nil
           lsp-auto-configure nil
           lsp-restart 'ignore)
     (lsp-workspace-folders-add root)
     (lsp))))

;;; vlie-input-test.el ends here
