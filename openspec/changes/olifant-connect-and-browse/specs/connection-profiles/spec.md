# Spec Delta

## Purpose

Defines how users create and manage saved database connections, and where their settings and secrets are stored, so credentials never end up in a plain file.

## ADDED Requirements

### Requirement: Manage connection profiles
The system SHALL let the user create, edit, duplicate, list and delete connection profiles, each with a unique name and a connection mode.

#### Scenario: Create a profile
- **WHEN** the user saves a new profile with a name not used by another profile
- **THEN** the profile appears in the profile list and is still there after the app restarts

#### Scenario: Duplicate name rejected
- **WHEN** the user saves a profile whose name matches an existing profile
- **THEN** the system refuses to save and says the name is taken

#### Scenario: Delete a profile
- **WHEN** the user deletes a profile
- **THEN** the profile and its stored password are removed

### Requirement: Profiles never contain secrets
The system SHALL store profiles in a plain file in the OS config directory and SHALL NOT write passwords, access tokens or private keys to it.

#### Scenario: Profile file inspected
- **WHEN** a profile with a saved password is written to disk
- **THEN** the profile file contains no password text

### Requirement: Passwords in the OS keychain
The system SHALL store profile passwords in the OS keychain: macOS Keychain, Windows Credential Manager, or the Secret Service on Linux.

#### Scenario: Password saved and reused
- **WHEN** the user saves a profile with "remember password" and later connects
- **THEN** the system reads the password from the keychain without asking

#### Scenario: No keychain available
- **WHEN** no Secret Service is running on Linux
- **THEN** the system asks for the password at connect time and stores nothing

### Requirement: Read-only and production markers
The system SHALL let a profile be marked read-only or production, and SHALL show a coloured production marker wherever the profile's connection is shown.

#### Scenario: Production profile in use
- **WHEN** the user opens a connection from a profile marked production
- **THEN** every window and tab for that connection carries the production marker
