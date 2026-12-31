# The `stardome:defenses` module
Reports code that protects less than before. It compares the whole change: a protection that moves to another place or file, or is written in another way, has not been lost, and what was already weak is not reported. Each finding says what there was before, or what happens if nothing is said.

| Rule | What it reports | Severity |
|---|---|---|
| `stardome:defenses/unverified-certificate` | A connection that accepts any certificate, such as `verify=False` or `InsecureSkipVerify: true` | High |
| `stardome:defenses/open-cors` | A server that lets any website read its answers, also when it is what a library does if it is not told otherwise, such as `cors()` or `enableCors()` | High if the session is sent too; medium for the rest |
| `stardome:defenses/removed-access-check` | A route, function or class that is still there and no longer asks for a login or a permission | High; medium if a similar check appears elsewhere in the change |
| `stardome:defenses/disabled-protection` | Protection against forged requests (CSRF), token signatures, cookies, HTTPS or debug mode turned off; `helmet`, a rate limit or similar removed | Medium; low for headers |
| `stardome:defenses/widened-file-mode` | Code that lets any user change a file, such as `chmod(path, 0o777)` | Medium |

Tests are not looked at. In examples and documentation everything is low, and neither access checks nor open CORS are looked at.

## What `stardome:defenses` reads
JavaScript, TypeScript, Vue, Svelte, Astro, Python, Go, Rust, Java, Kotlin, C#, PHP and Ruby. Comments do not count, and neither does what is inside a string.

**Access checks** are recognised by the usual marks of the frameworks and by their name (`requireAuth`, `login_required`, `verifyToken`…):

- **Decorators, annotations and attributes:** Flask, Django, NestJS, Spring, Jakarta, ASP.NET, Symfony.
- **Per route:** Express and similar, Gin, Echo and similar, Laravel, ASP.NET, FastAPI (`Depends`), tRPC and the rules of Spring Security.
- **For everything:** `app.use(…)`, `before_action` in Rails, middleware in Laravel, Django and ASP.NET, `permission_classes` in Django REST framework.

## What `stardome:defenses` misses
- **A check written inside the function,** such as an `if (!user.isAdmin)` that is deleted, and a check with a name that says nothing about access.
- **Whether a check does its job.** It sees that the mark is there, not what the check decides. A role replaced by a wider one, or one check removed among several, is not reported either.
- **Access in Rust,** and in frameworks other than those above.
- **What is protected from a file that has not changed.** If the check already existed there, its removal here is reported needlessly.
- A route that changes its address, or a function that changes its name, at the same time as it loses its check.
- Values that come from a variable or from the settings of the server, and other ways of writing the same thing.
- Code in other languages, and settings files such as `application.yml` or `nginx.conf`.
