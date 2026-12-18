====================================
Inventory synchronization runbook
====================================

:Author: Operations Engineering
:Version: 2.4
:Status: Approved
:Language: en-US

.. contents:: Table of contents
   :local:
   :depth: 2

Scope
=====

This runbook documents the inventory reconciliation process. Operators use
the report to identify changes, run a dry run and inspect the journal. For
application details, see :ref:`configuration` and :ref:`status-fields`.

.. note::

   The example host and stock identifiers are synthetic. All times are UTC.
   A reconciliation never skips its verification stage, even after a retry.

Workflow
========

#. Create a snapshot of the current quantities.
#. Read the proposed manifest and inspect its checksum.

   * Confirm that the expected revision is known.
   * Review changes grouped by ``warehouse_id`` and by ``sku``.

#. Start the verification task using the required flags.
#. Review the audit result and commit the accepted changes.

.. _configuration:

Configuration
-------------

Set the environment in a local configuration file:

.. code-block:: yaml
   :caption: local.yml

   service:
     endpoint: https://warehouse.example.invalid
     timeout: 15s
   retry:
     attempts: 3
     initial_delay: 250ms
   audit:
     enabled: true

The following command starts a dry run:

.. code-block:: bash

   reconcile --config local.yml \
       --manifest snapshots/today.json \
       --dry-run --format json

In ``--dry-run`` mode, the worker checks changes without storing a new
authoritative inventory revision.

.. _status-fields:

Status fields
-------------

.. list-table:: Run states
   :header-rows: 1
   :widths: 20 50 30

   * - State
     - Description
     - Operator action
   * - ``pending``
     - Worker is waiting for available resources.
     - Review worker capacity.
   * - ``conflict``
     - The expected revision has changed since validation.
     - Create a new snapshot.
   * - ``complete``
     - The journal contains a committed revision.
     - Inspect the final report.

Example audit response
~~~~~~~~~~~~~~~~~~~~~~

.. code-block:: json
   :linenos:

   {
     "revision": 42,
     "state": "complete",
     "changes": [{"sku": "BOX-1001", "delta": 8}],
     "notes": ["Reconciled with the North depot", "数量已核实"]
   }

Reference terminology
=====================

``revision``
    A monotonically increasing identifier for a warehouse snapshot.

``journal``
    An append-only record of accepted operations and their results.

See the `Python documentation`_ for an example of structured error handling.

.. _Python documentation: https://docs.python.org/

Calculation
-----------

The number of units available after reconciliation is
:math:`v_{new} = \max(v_{old} + \Delta, 0)`.

.. math::

   q_{available} = q_{total} - q_{reserved}

Troubleshooting
---------------

.. warning::

   If a manifest checksum changes, refresh the input before starting the
   verification operation. A stale manifest may omit legitimate transactions.

Report a problem with the operation reference, the timestamp [#]_ and the
last successful revision.

.. [#] Record timestamps with their explicit UTC offset.
