# Spec Delta

## Purpose

Defines how Olifant opens a Postgres connection from a saved profile, in direct mode or through the built-in Cloud SQL connector, with no external proxy process or driver setup.

## ADDED Requirements

### Requirement: Direct connection
The system SHALL connect to a Postgres host over TCP, defaulting to port 5432, with TLS according to the profile's SSL mode, authenticating by password or client certificate.

#### Scenario: Successful direct connection
- **WHEN** the user connects with a valid direct profile
- **THEN** the connection opens and the schema tree loads

#### Scenario: Wrong password
- **WHEN** the server rejects the credentials
- **THEN** the system shows the server's error and leaves the profile unchanged

#### Scenario: Certificate verification fails
- **WHEN** the profile requires certificate verification and the server certificate is invalid
- **THEN** the connection is refused and the error names the verification failure

### Requirement: Cloud SQL native connection
The system SHALL connect to a Cloud SQL for Postgres instance, identified by project, region and instance name, using a built-in connector that needs no proxy process.

#### Scenario: Connect with Application Default Credentials
- **WHEN** the user connects with a Cloud SQL profile and Application Default Credentials are present
- **THEN** the system obtains a short-lived client certificate, opens mutual TLS to the instance on port 3307, verifies the server against the instance CA, and the connection opens

#### Scenario: Service-account key
- **WHEN** the profile names a service-account key file
- **THEN** the system uses that key instead of Application Default Credentials

#### Scenario: Missing credentials
- **WHEN** no Google credentials are found
- **THEN** the system tells the user to run `gcloud auth application-default login` or choose a key file

#### Scenario: Admin API unavailable or role missing
- **WHEN** the Cloud SQL Admin API is disabled or the user lacks the Cloud SQL Client role
- **THEN** the error names the missing API or role

### Requirement: Cloud SQL IAM login
The system SHALL support automatic IAM database authentication for Cloud SQL profiles, so that the profile stores only the user name and no password.

#### Scenario: IAM user login
- **WHEN** the profile uses IAM login with a user's email address
- **THEN** the connection authenticates without a stored password

#### Scenario: Service-account user name
- **WHEN** the profile uses a service account
- **THEN** the database user is the account email without the `.gserviceaccount.com` suffix

#### Scenario: Database password instead
- **WHEN** the profile uses a database password for Cloud SQL
- **THEN** the system authenticates with the password from the keychain

### Requirement: Certificate renewal
The system SHALL renew the Cloud SQL client certificate before it expires, and open connections SHALL keep working across renewal.

#### Scenario: Connection older than the certificate lifetime
- **WHEN** a Cloud SQL connection stays open past one certificate lifetime
- **THEN** it keeps working, and a new connection made afterwards also succeeds

### Requirement: IP type selection
The system SHALL let a Cloud SQL profile choose public, private or Private Service Connect addressing, and SHALL NOT create a network path that does not exist.

#### Scenario: Private IP unreachable
- **WHEN** the profile uses private IP and the machine has no route to it
- **THEN** the connection fails with a message that a VPN or bastion is needed

### Requirement: Connections never block the interface
The system SHALL perform connection and database work off the UI thread, and SHALL let the user cancel a connection attempt.

#### Scenario: Slow connect
- **WHEN** a connection attempt is waiting on the network
- **THEN** the interface stays responsive and shows a cancel action
