---
title: "How-to: turn on Timestral"
parent: Read the evidence
grand_parent: Guides
nav_order: 4.2
summary: "Turn on the forecast service in the demo, on your own server or on Kubernetes, check that it answers, and turn it off"
---

# Turn on the forecast service

Timestral is a forecast model of Mistral AI. In Tumult it runs in a container
of its own, the **forecast service**. It is off by default, and Tumult then
uses its [built-in model](forecasting.md#the-two-models).

```mermaid
flowchart LR
    accTitle: Three ways to turn on the forecast service
    accDescr: In each of the three ways you do the same. Start the forecast service, give tumultd its address, check that it answers, and load the page Metrics.
    where{Where does<br/>Tumult run?} --> demo[The demo]
    where --> own[Your own server]
    where --> k8s[Kubernetes]
    demo --> start[Start the service,<br/>and give tumultd<br/>its address]
    own --> start
    k8s --> start
    start --> check[Check that<br/>it answers]
    check --> page[Load Metrics]
```

## Before you start

| You need | How much |
|---|---|
| Memory | The container may use 2 GB. In the demo it used about 220 MB |
| Disk | 1.55 GB for the image, and 21 MB for the model |
| Processor | No graphics card. It uses four threads |
| Network, to build the image | Debian, PyPI, `download.pytorch.org` and `github.com` |
| Network, at the first start | `huggingface.co`, and the host it sends the download to |
| Network, after that | None |
| A licence that fits | [Read it first](forecast-sidecar.md#the-licence-of-the-model). A company with a revenue of more than 20 million US dollars a month may not use the model without an agreement with Mistral AI |

No release has the image, so you build it from the source. Has your server no
internet? See [A host without internet](forecast-sidecar.md#a-host-without-internet).

## In the demo

### Turn it on

You ran `make demo` once, so there is a file `.env`. In the `tumult` folder:

```bash
echo 'TUMULTD_FORECAST_URL=http://forecastd:8700' >> .env
COMPOSE_PROFILES=forecast make demo
```

The first line tells `tumultd` where the service is. The second one starts
it. `.env` keeps both, so a plain `make demo` starts it again next time.

### Check that it answers

```bash
docker exec tumult-kronika-tumultd curl -s http://forecastd:8700/healthz
```

**You should see** `"status": "ok"` and `"model": "timestral"`. Now load
**Metrics** again. The badge beside the prediction says **predicted by
Timestral**.

![The page Metrics with the badge predicted by Timestral](../images/3.2.0/screenshots/metrics-forecast-timestral.png)

### Turn it off

```bash
sed -i '/^TUMULTD_FORECAST_URL=/d' .env
COMPOSE_PROFILES= make demo
```

The container goes. The model stays in its volume, so the next start does not
download it.

## On your own server, with Docker Compose

Here `tumultd` runs as a program, as in
[Your own server](../get-started/your-own-server.md), and Docker runs the
forecast service beside it.

### Turn it on

1. Get the source, and go into its folder:

   ```bash
   git clone https://github.com/mwigge/tumult.git
   cd tumult
   ```

2. Write this file as `forecast.yml` in that folder:

   ```yaml
   name: tumult-forecast
   services:
     forecastd:
       build: ./forecastd
       image: tumult-forecastd:0.1.0
       ports:
         - "127.0.0.1:8700:8700"   # this machine only
       volumes:
         - model:/cache/hf         # keeps the model
       read_only: true
       tmpfs:
         - /tmp
       cap_drop: [ALL]
       security_opt: ["no-new-privileges:true"]
       mem_limit: 2g
       restart: unless-stopped
   volumes:
     model:
   ```

3. Build it and start it. It waits until the model is loaded:

   ```bash
   docker compose -f forecast.yml up -d --build --wait
   ```

4. Give `tumultd` the address, and start it again:

   | `tumultd` runs | Do this |
   |---|---|
   | In a terminal | Stop it, and start it with `TUMULTD_FORECAST_URL=http://127.0.0.1:8700` before the command |
   | With systemd | Add the line `TUMULTD_FORECAST_URL=http://127.0.0.1:8700` to `/etc/tumult/tumultd.env`, then `sudo systemctl restart tumultd` |
   | In a container of your own | Put `forecastd` in the same Compose file, without `ports`, and use `http://forecastd:8700` |

### Check that it answers

```bash
curl -s http://127.0.0.1:8700/healthz
```

**You should see** `"status": "ok"` and `"model": "timestral"`. Then ask for a
forecast of two steps:

```bash
curl -s http://127.0.0.1:8700/forecast -H 'content-type: application/json' \
  -d '{"context":[10,12,11,13,12,14,13,15],"horizon":2,"quantile_levels":[0.1,0.5,0.9]}'
```

**You should see** `quantiles` with two groups of three numbers: the lower
edge, the expected value and the upper edge. Now load **Metrics** again. The
badge beside the prediction says **predicted by Timestral**.

### Turn it off

Take `TUMULTD_FORECAST_URL` away and start `tumultd` again. Then:

```bash
docker compose -f forecast.yml down
```

`down -v` deletes the downloaded model too.

## On Kubernetes

`tumultd` runs there already, as in
[Production deployment](production-deployment.md). The pod of the service has
no way out to the internet, so you put the model in its volume yourself. You need a registry of your own for the image.

### Turn it on

1. Build the image from the source of Tumult and push it. Write your registry
   in place of `registry.example.org`:

   ```bash
   docker build -t registry.example.org/tumult-forecastd:0.1.0 forecastd
   docker push registry.example.org/tumult-forecastd:0.1.0
   ```

2. In `deploy/k8s/tumult-forecastd.yaml`, write that name at `image:`.

3. Download the two files of the model:

   ```bash
   REV=bdd20cfc15a3fea0e4cb5ccef37f8d3ca7aa335f
   mkdir -p timestral-5m
   for f in config.json model.safetensors; do
     curl -fL -o "timestral-5m/$f" "https://huggingface.co/mistralai/Timestral-5M/resolve/$REV/$f"
   done
   ```

4. Make the service, with no pod yet, and a small pod that can write to its
   volume:

   ```bash
   kubectl apply -f deploy/k8s/tumult-forecastd.yaml
   kubectl scale deployment/tumult-forecastd --replicas=0
   kubectl apply -f - <<'YAML'
   apiVersion: v1
   kind: Pod
   metadata: { name: forecast-model-copy }
   spec:
     securityContext: { runAsUser: 10002, runAsGroup: 10002, fsGroup: 10002 }
     containers:
       - name: copy
         image: busybox:1.37
         command: ["sleep", "3600"]
         volumeMounts:
           - { name: weights, mountPath: /weights }
     volumes:
       - name: weights
         persistentVolumeClaim: { claimName: tumult-forecastd-weights }
   YAML
   kubectl wait --for=condition=Ready pod/forecast-model-copy --timeout=120s
   ```

5. Copy the files, remove the small pod, and start the service:

   ```bash
   kubectl cp timestral-5m/config.json forecast-model-copy:/weights/config.json
   kubectl cp timestral-5m/model.safetensors forecast-model-copy:/weights/model.safetensors
   kubectl delete pod forecast-model-copy
   kubectl scale deployment/tumult-forecastd --replicas=1
   kubectl rollout status deployment/tumult-forecastd
   ```

6. Give `tumultd` the address. It starts again by itself:

   ```bash
   kubectl set env deployment/tumultd TUMULTD_FORECAST_URL=http://tumult-forecastd:8700
   kubectl rollout status deployment/tumultd
   ```

   Do you keep `deploy/k8s/tumultd.yaml` in Git? Take the `#` away from the
   line `TUMULTD_FORECAST_URL` there too, or the next `apply` turns it off.

### Check that it answers

This asks from the pod of `tumultd`, so it checks the network rule too:

```bash
kubectl exec deployment/tumultd -- curl -s http://tumult-forecastd:8700/healthz
```

**You should see** `"status": "ok"` and `"model": "timestral"`. Now load
**Metrics** again.

### Turn it off

```bash
kubectl set env deployment/tumultd TUMULTD_FORECAST_URL-
kubectl scale deployment/tumult-forecastd --replicas=0
```

`kubectl delete -f deploy/k8s/tumult-forecastd.yaml` removes the service, and
the volume with the model too.

## It does not work

Look at the badge and the text under the chart first, then at the log of the service:

| Where | Its log |
|---|---|
| The demo | `docker logs tumult-kronika-forecastd` |
| Docker Compose | `docker compose -f forecast.yml logs forecastd` |
| Kubernetes | `kubectl logs deployment/tumult-forecastd` |

![The page Metrics with the sentence The forecast service did not answer, so the built-in model made this forecast](../images/3.2.0/screenshots/metrics-service-away.png)

| You see | Why | Do this |
|---|---|---|
| The badge **predicted by the built-in model**, and no other sentence | `tumultd` has no address of the service | Set `TUMULTD_FORECAST_URL` and start `tumultd` again |
| "The forecast service did not answer, so the built-in model made this forecast." | The service is still loading, is down, or the address is wrong | Do the check above. When it answers, wait 30 seconds and load the page again: `tumultd` leaves a service that failed alone for that long |
| The badge **predicted by Timestral**, but you stopped the service | You see a stored answer. On the range of 1 hour it can stay for a minute | Choose another range, or load the page again in a minute. See [stored answers](forecast-sidecar.md#stored-answers) |
| `tumultd` does not start, and the error begins with `TUMULTD_FORECAST_URL:` | The address is not an `http` or `https` URL | Correct it, such as `http://127.0.0.1:8700` |
| `startup.failed` in the log, and an error about a download | The container does not reach `huggingface.co` | Open the network for the first start, or [bring the files yourself](forecast-sidecar.md#a-host-without-internet) |
| `startup.failed` with `hash to ..., not the pinned ...` | The files are not the ones that Tumult was tested with | Download them again, with the revision above. See [the fingerprint](forecast-sidecar.md#the-fingerprint-of-the-model-files) |
| `startup.failed` with `has no config.json` | The volume is empty, or the files are in a folder inside it | Put both files at the top of it |
| `startup.failed` after you chose another size | The revision and the fingerprint are still those of the size `5M` | Set all three together: [Another size](forecast-sidecar.md#another-size) |
| The container stops with code 137 | It ran out of memory | Give it 2 GB |
| `ImagePullBackOff` on Kubernetes | No release has the image | Build it, push it, and write its name in the manifest |
| The build stops at a download | A proxy or a firewall blocks one of the hosts above | Build on a machine with internet, and [move the image](forecast-sidecar.md#a-host-without-internet) |
| "This server has no definition of the numbers of a service" | Your server has a metrics folder of its own, without the new files | Copy `metrics/service_*.yaml` of the source to that folder |
| "No service answered a request" | No service sends its requests to Tumult | See [Send telemetry](send-telemetry.md) |

Whatever goes wrong here, Tumult goes on. The built-in model makes the
forecasts until the service answers.

## Next

- [The forecast service, all settings](forecast-sidecar.md)
- [How good are the forecasts?](forecast-quality.md)
- [Forecasting](forecasting.md): how to read a band
