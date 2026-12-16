# The image is built by CI, which first builds maarse-host for this architecture (see
# .github/workflows/home-assistant-addon.yml) and puts it next to this file.
ARG BUILD_FROM
FROM ${BUILD_FROM}

COPY maarse-host /usr/local/bin/maarse-host
COPY run.sh /run.sh
RUN chmod 0755 /usr/local/bin/maarse-host /run.sh

CMD [ "/run.sh" ]
