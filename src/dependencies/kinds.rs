use crate::content::RepoPath;

pub const ECOSYSTEMS: [&str; 13] = [
    "npm",
    "PyPI",
    "crates.io",
    "Go",
    "Maven",
    "NuGet",
    "Packagist",
    "RubyGems",
    "Hex",
    "Pub",
    "SwiftURL",
    "Hackage",
    "CRAN",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    pub ecosystem: &'static str,
    pub role: Role,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Lock(&'static str),
    Pins,
    Direct(&'static str, Reader),
    Manifest(Reader),
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reader {
    Npm,
    Cargo,
    Python,
    Pipfile,
    Composer,
    Lines(&'static [&'static str]),
}

pub const CODE: &[&str] = &["\"", "'", "=", "<", ">", ":"];
const NUGET: &[&str] = &["PackageReference", "PackageVersion"];
const MAVEN: &[&str] = &["ersion", "artifactId"];

impl Kind {
    pub fn staged(self) -> Option<&'static str> {
        match self.role {
            Role::Lock(name) | Role::Direct(name, _) => Some(name),
            Role::Pins => Some("requirements.txt"),
            Role::Manifest(_) | Role::Unsupported => None,
        }
    }
}

pub fn of(path: &RepoPath) -> Option<Kind> {
    let path = str::from_utf8(path.as_bytes()).ok()?;
    let mut parts = path.rsplit('/');
    let name = parts.next()?;
    let folder = parts.next().unwrap_or_default();
    if path.split('/').any(|part| part == "node_modules") {
        return None;
    }
    let (ecosystem, role) = named(name).or_else(|| guessed(name, folder))?;
    Some(Kind { ecosystem, role })
}

fn named(name: &str) -> Option<(&'static str, Role)> {
    use Role::{Direct, Lock, Manifest, Unsupported};
    Some(match name {
        "package-lock.json" => ("npm", Lock("package-lock.json")),
        "npm-shrinkwrap.json" => ("npm", Lock("npm-shrinkwrap.json")),
        "yarn.lock" => ("npm", Lock("yarn.lock")),
        "pnpm-lock.yaml" => ("npm", Lock("pnpm-lock.yaml")),
        "bun.lock" => ("npm", Lock("bun.lock")),
        "package.json" => ("npm", Manifest(Reader::Npm)),
        "poetry.lock" => ("PyPI", Lock("poetry.lock")),
        "Pipfile.lock" => ("PyPI", Lock("Pipfile.lock")),
        "pdm.lock" => ("PyPI", Lock("pdm.lock")),
        "uv.lock" => ("PyPI", Lock("uv.lock")),
        "pylock.toml" => ("PyPI", Lock("pylock.toml")),
        "pyproject.toml" => ("PyPI", Manifest(Reader::Python)),
        "Pipfile" => ("PyPI", Manifest(Reader::Pipfile)),
        "setup.py" | "setup.cfg" => ("PyPI", Manifest(Reader::Lines(CODE))),
        "Cargo.lock" => ("crates.io", Lock("Cargo.lock")),
        "Cargo.toml" => ("crates.io", Manifest(Reader::Cargo)),
        "go.mod" => ("Go", Lock("go.mod")),
        "gradle.lockfile" | "buildscript-gradle.lockfile" => ("Maven", Lock("gradle.lockfile")),
        "verification-metadata.xml" => ("Maven", Lock("gradle/verification-metadata.xml")),
        "pom.xml" => ("Maven", Direct("pom.xml", Reader::Lines(MAVEN))),
        "build.gradle" | "build.gradle.kts" | "libs.versions.toml" => {
            ("Maven", Manifest(Reader::Lines(CODE)))
        }
        "packages.lock.json" => ("NuGet", Lock("packages.lock.json")),
        "packages.config" => ("NuGet", Lock("packages.config")),
        "Directory.Packages.props" => ("NuGet", Manifest(Reader::Lines(NUGET))),
        "composer.lock" => ("Packagist", Lock("composer.lock")),
        "composer.json" => ("Packagist", Manifest(Reader::Composer)),
        "Gemfile.lock" | "gems.locked" => ("RubyGems", Lock("Gemfile.lock")),
        "Gemfile" | "gems.rb" => ("RubyGems", Manifest(Reader::Lines(CODE))),
        "mix.lock" => ("Hex", Lock("mix.lock")),
        "mix.exs" => ("Hex", Manifest(Reader::Lines(CODE))),
        "pubspec.lock" => ("Pub", Lock("pubspec.lock")),
        "pubspec.yaml" => ("Pub", Manifest(Reader::Lines(CODE))),
        "Package.resolved" => ("SwiftURL", Lock("Package.resolved")),
        "Package.swift" => ("SwiftURL", Manifest(Reader::Lines(CODE))),
        "cabal.project.freeze" => ("Hackage", Lock("cabal.project.freeze")),
        "stack.yaml.lock" => ("Hackage", Lock("stack.yaml.lock")),
        "stack.yaml" => ("Hackage", Manifest(Reader::Lines(CODE))),
        "renv.lock" => ("CRAN", Lock("renv.lock")),
        "bun.lockb" | "deno.json" | "deno.jsonc" | "deno.lock" | "Podfile" | "Podfile.lock"
        | "Cartfile" | "Cartfile.resolved" | "conanfile.txt" | "conanfile.py" | "conan.lock"
        | "vcpkg.json" | "environment.yml" | "environment.yaml" | "conda-lock.yml"
        | "pixi.lock" | "pixi.toml" | "build.sbt" | "deps.edn" | "project.clj" | "rebar.config"
        | "rebar.lock" | "shard.yml" | "shard.lock" | "flake.lock" | "MODULE.bazel"
        | "MODULE.bazel.lock" | "cpanfile" | "Manifest.toml" | "go.work" | "paket.dependencies"
        | "paket.lock" | "build.zig.zon" => ("", Unsupported),
        _ => return None,
    })
}

fn guessed(name: &str, folder: &str) -> Option<(&'static str, Role)> {
    let (stem, extension) = name.rsplit_once('.')?;
    match extension {
        "txt" if stem.contains("requirements") || folder == "requirements" => {
            Some(("PyPI", Role::Pins))
        }
        "in" if stem.contains("requirements") || folder == "requirements" => {
            Some(("PyPI", Role::Manifest(Reader::Lines(CODE))))
        }
        "csproj" => Some(("NuGet", Role::Direct("project.csproj", Reader::Lines(NUGET)))),
        "fsproj" | "vbproj" => Some(("NuGet", Role::Manifest(Reader::Lines(NUGET)))),
        "gemspec" => Some(("RubyGems", Role::Manifest(Reader::Lines(CODE)))),
        "cabal" if !stem.is_empty() => Some(("Hackage", Role::Manifest(Reader::Lines(CODE)))),
        _ => None,
    }
}
