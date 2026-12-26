---
title: tumult-kafka
parent: Plugins
nav_order: 7
---

# tumult-kafka

Break a Kafka broker and read the health of the cluster. The probes call
the Kafka command line tools over the network. The faults act on the
machine they run on, so run them on the broker host.

```mermaid
flowchart LR
    accTitle: Where the Kafka steps run
    accDescr: The probes run where Tumult runs and ask the cluster over the network. A fault must run on the broker host, so a step reaches that host through tumult-ssh, or Tumult runs there.
    tumult[tumult] -->|probes: Kafka tools| cluster[(Kafka cluster)]
    tumult -->|faults: tumult-ssh| broker[Broker host]
    broker --> cluster
```

## Faults

| Action | What it does | Arguments |
|---|---|---|
| `kill-broker` | Sends a signal to the Kafka broker process on this machine | `signal` (`KILL`) |
| `partition-broker` | Runs on the machine of the broker, and fails when `broker_ip` is not one of its addresses. With `iptables`, drops the Kafka traffic both ways between `broker_ip` and each address of `cluster_ips`: connections a peer opens to the broker's `kafka_port`, connections the broker opens to a peer's `kafka_port`, and their answers. Nothing else is dropped. When one rule can not be added, it removes the rules it added and fails. | `broker_ip`, `cluster_ips` (comma-separated), both required; `kafka_port` (9092) |
| `partition-broker-rollback` | Removes those rules, and those an older version added, each only where it is there. Safe to run twice. | Same as `partition-broker` |
| `add-broker-latency` | Adds latency to the Kafka port with `tc netem` | `interface` (`eth0`), `delay_ms` (100), `jitter_ms` (10), `kafka_port` (9092) |

The network faults need Linux and root. To remove the latency, run
`reset-tc` of [tumult-network](tumult-network.md) on the same interface.

## Probes

| Probe | Result | Arguments |
|---|---|---|
| `consumer-lag` | The lag of a consumer group, summed over all partitions | `consumer_group` (required), `kafka_bootstrap` (`localhost:9092`) |
| `under-replicated` | The number of under-replicated partitions, 0 when healthy | `kafka_bootstrap` |
| `broker-count` | The number of brokers in the cluster | `kafka_bootstrap` |
| `topic-exists` | `true` when the topic is there, else `false` | `topic` (required), `kafka_bootstrap` |
| `wait-topic` | Waits until the topic is there, then prints `true`; fails when the deadline, in seconds of wall-clock time, has passed | `topic` (required), `deadline_s` (30, 1 to 600), `kafka_bootstrap` |

| Action | What it does | Arguments |
|---|---|---|
| `create-topic` | Creates a topic for a test, if it is not there. Its name starts with `tumult` and `.`, `_` or `-`. | `topic` (required), `partitions` (1), `replication_factor` (1), `kafka_bootstrap` |

`broker-count`, `topic-exists`, `wait-topic` and `create-topic` also take
`container_id` and `runtime`. With `container_id` the tool runs inside
that container, from `/opt/kafka/bin`, as `docker exec` does.

A probe runs the tool from the path of the steps: `kafka-topics`, or
`kafka-topics.sh` of an Apache Kafka install. Link the tools of
`/opt/kafka/bin` into `/usr/local/bin` if they are not there, or list
`/opt/kafka/bin` under `step_path` of the tool policy. A probe whose
query fails exits with the message of the Kafka tool and prints no number.

## Example: kill a broker

```toon
title: Kafka survives broker failure
description: Kill a broker and verify consumer lag recovers

steady_state_hypothesis:
  title: No under-replicated partitions
  probes[1]:
    - name: check-replicas
      activity_type: probe
      provider:
        type: script
        plugin: tumult-kafka
        function: under-replicated
        arguments:
          kafka_bootstrap: "broker-1:9092"
      tolerance:
        type: exact
        value: 0

method[1]:
  - name: kill-broker-2
    activity_type: action
    provider:
      type: native
      plugin: tumult-ssh
      function: execute
      arguments:
        host: broker-2
        user: kafka
        key_file: /home/ops/.ssh/id_ed25519
        command: pkill -KILL -f kafka.Kafka

rollbacks[1]:
  - name: restart-broker
    activity_type: action
    provider:
      type: native
      plugin: tumult-ssh
      function: execute
      arguments:
        host: broker-2
        user: kafka
        key_file: /home/ops/.ssh/id_ed25519
        command: /opt/kafka/bin/kafka-server-start.sh -daemon /opt/kafka/config/server.properties
```

The probe is a script of the bundled plugin. Its argument
`kafka_bootstrap` reaches the script as `TUMULT_KAFKA_BOOTSTRAP`. The
kill goes to the broker host through [tumult-ssh](tumult-ssh.md). Allow
the two SSH commands before the run: see
[allow a command first](tumult-ssh.md#allow-a-command-first).

## Example: a topic for the test

Each step runs the Kafka tool inside the broker container `kafka-1`.

```toon
title: A topic for the test is there and the cluster has its brokers
description: Create a topic, wait for it, then read it and the brokers

method[4]:
  - name: create-the-topic
    activity_type: action
    provider:
      type: script
      plugin: tumult-kafka
      function: create-topic
      arguments:
        container_id: kafka-1
        topic: tumult-orders
        partitions: 3
  - name: wait-for-the-topic
    activity_type: probe
    provider:
      type: script
      plugin: tumult-kafka
      function: wait-topic
      arguments:
        container_id: kafka-1
        topic: tumult-orders
        deadline_s: 20
    tolerance:
      type: exact
      value: true
  - name: the-topic-is-there
    activity_type: probe
    provider:
      type: script
      plugin: tumult-kafka
      function: topic-exists
      arguments:
        container_id: kafka-1
        topic: tumult-orders
    tolerance:
      type: exact
      value: true
  - name: three-brokers
    activity_type: probe
    provider:
      type: script
      plugin: tumult-kafka
      function: broker-count
      arguments:
        container_id: kafka-1
    tolerance:
      type: exact
      value: 3
```
