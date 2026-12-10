# Tool Guidelines

> Conventions `genfiles` actually follows, written from the current code.

## Overview

A single-file developer tool that generates large test folders for manual benchmarks. It is not shipped and has no database or logging framework.

## Guidelines Index

| Guide | Description | Status |
|-------|-------------|--------|
| [Directory Structure](./directory-structure.md) | The single entry and its inputs/outputs | Filled |
| [Quality Guidelines](./quality-guidelines.md) | `%TEMP%`-only writes, marker-guarded cleanup, CLI exceptions | Filled |

## Maintenance

- Update a guide when the code changes the convention it states; do not describe aspirational patterns.
- Keep the guide list equal to the files in this directory; delete a guide that no longer applies instead of leaving it as a template.

**Language**: All documentation is written in **English**.
